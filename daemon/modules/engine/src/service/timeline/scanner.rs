use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use futures::TryStreamExt as _;
use jiff::Timestamp;
use tokio::sync::Semaphore;

use crate::{
    core::{
        media::{ImageInspector, MediaKind, ffprobe::Ffprobe},
        nfs::driver::archive::{ArchiveIdentity, FileStorageArchive, SourceFingerprint},
        work::{IoPools, IoScope, WorkClass},
    },
    model::{FsEntry, FsEntryDetail, NestedPathBuf},
    service::storage::StorageService,
};
use crate::{
    prelude::*,
    service::library::LibraryConfig,
    service::listing::{NameIndex, NameKind, NameRow},
};

use super::{DateRules, TimelineBatch, TimelineDate, TimelineFileVersion, TimelineIndex, TimelineKind, TimelineRow, TimelineZone};

/// How many files and rows one write holds at most.
const BATCH_SIZE: usize = 200;

/// How many local images and videos of one directory have their dates read at once.
const LOCAL_READS: usize = 4;

/// Shared resources used to enumerate files and read media metadata.
pub struct ScanResources {
    pub storage: Arc<StorageService>,
    pub ffprobe: Ffprobe,
    pub io_pools: Arc<IoPools>,
}

/// How many extractions and ffprobe processes aggregation runs at once, apart from the limits of browsing.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ScanLimits {
    pub extractions: usize,
    pub probes: usize,
}

/// The range to aggregate and the generation to record.
pub struct TimelineScan<'a> {
    pub library: &'a LibraryConfig,
    /// The Library-relative path to scan from. The root of the Library is `/`.
    pub scope: &'a str,
    pub generation: i64,
    /// Whether only a changed range is aggregated. The sweep of a full aggregation keeps the rows moved while it runs.
    pub scoped: bool,
    /// The number of files and of Entries inside archives that were processed.
    pub progress: &'a AtomicU64,
}

/// A local file that the scan found, before it is decided whether to read it again.
struct Candidate {
    local: PathBuf,
    relative: String,
    size: u64,
    modified: Option<Timestamp>,
    readonly: bool,
    content: CandidateKind,
}

enum CandidateKind {
    Media(MediaKind),
    Archive,
}

/// What an archive is read for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchiveRead {
    /// For the timeline's rows and for the name index's insides.
    Timeline,
    /// For the name index's insides alone, when the timeline skips the archive. No image or video is extracted.
    NamesOnly,
}

/// The folders and Entries inside an archive that are not hidden, collected by their joined Library-relative paths, in the form the name index holds.
#[derive(Default)]
struct ArchiveNames {
    /// From the Library-relative path of a folder to the names and kinds of its direct children.
    folders: BTreeMap<String, BTreeMap<String, NameKind>>,
}

impl ArchiveNames {
    /// Adds `entry`, which is inside the archive at `prefix`, with the folders on its way.
    fn add(&mut self, prefix: &str, entry: &FsEntry) {
        let Some(row) = TimelineScanner::name_row(entry) else {
            return;
        };
        let segments = entry.path.split('/').filter(|segment| !segment.is_empty()).collect::<Vec<_>>();
        let mut folder = prefix.to_string();
        for segment in segments.iter().take(segments.len().saturating_sub(1)) {
            self.folders.entry(folder.clone()).or_default().insert((*segment).to_string(), NameKind::Folder);
            folder = format!("{folder}/{segment}");
        }
        self.folders.entry(folder).or_default().entry(row.name).or_insert(row.kind);
    }

    fn into_folders(self) -> Vec<(String, Vec<NameRow>)> {
        self.folders
            .into_iter()
            .map(|(folder, children)| (folder, children.into_iter().map(|(name, kind)| NameRow { name, kind }).collect()))
            .collect()
    }
}

/// An archive that is open, the prefix of the Library-relative paths of its Entries, and the last resort for their dates.
struct OpenArchive {
    archive: FileStorageArchive,
    prefix: String,
    fallback: Option<Timestamp>,
    depth: usize,
}

/// Scans a Library, reads the timeline dates of its images and videos, and writes them to the timeline index.
///
/// Right before it writes, it checks, holding the lock of the Library, that the file the rows belong to has not changed since it was read.
/// The daemon's own changes are applied under the same lock, so nothing that was read before a change is written after it.
pub(crate) struct TimelineScanner {
    storage: Arc<StorageService>,
    io_pools: Arc<IoPools>,
    index: Arc<TimelineIndex>,
    names: Arc<NameIndex>,
    ffprobe: Ffprobe,
    zone: TimelineZone,
    rules: DateRules,
    extractions: Arc<Semaphore>,
    probes: Arc<Semaphore>,
    locks: Mutex<HashMap<String, Arc<TokioMutex<()>>>>,
    slots: Mutex<HashMap<String, Arc<TokioMutex<()>>>>,
}

impl TimelineScanner {
    pub fn new(resources: ScanResources, index: Arc<TimelineIndex>, names: Arc<NameIndex>, zone: TimelineZone, rules: DateRules, limits: ScanLimits) -> Self {
        Self {
            storage: resources.storage,
            io_pools: resources.io_pools,
            index,
            names,
            ffprobe: resources.ffprobe,
            zone,
            rules,
            extractions: Arc::new(Semaphore::new(limits.extractions)),
            probes: Arc::new(Semaphore::new(limits.probes)),
            locks: Mutex::new(HashMap::new()),
            slots: Mutex::new(HashMap::new()),
        }
    }

    /// The lock of a Library, which the writes of aggregation and the daemon's own changes take.
    pub fn lock(&self, library: &str) -> Arc<TokioMutex<()>> {
        self.locks.lock().entry(library.to_string()).or_default().clone()
    }

    /// The turns of the aggregations that run in the same Library. An aggregation gives up its turn after each folder, to let a waiting one go on.
    fn slot(&self, library: &str) -> Arc<TokioMutex<()>> {
        self.slots.lock().entry(library.to_string()).or_default().clone()
    }

    pub async fn scan(&self, target: &TimelineScan<'_>) -> Result<()> {
        self.scan_background(target).await
    }

    async fn scan_background(&self, target: &TimelineScan<'_>) -> Result<()> {
        let local = Self::local_path(target.library, target.scope);
        if !Self::is_hidden(target.scope) {
            match tokio::fs::symlink_metadata(&local).await {
                Ok(meta) if meta.is_dir() => {
                    if target.scope != "/" {
                        self.names.upsert(&target.library.id, target.scope, NameKind::Folder, target.generation).await;
                    }
                    self.walk(target, local).await?;
                }
                Ok(meta) if meta.is_file() => {
                    let slot = self.slot(&target.library.id);
                    let _turn = slot.lock().await;
                    let parent = local.parent().map(Path::to_path_buf).unwrap_or_else(|| local.clone());
                    let name = local.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                    let entries = {
                        // The same ordering with the daemon's own changes as in `walk`.
                        let lock = self.lock(&target.library.id);
                        let _guard = lock.lock().await;
                        let entries = self.entries(&parent).await?.into_iter().filter(|entry| Self::name(&entry.path) == name).collect::<Vec<_>>();
                        if let Some(row) = entries.first().and_then(Self::name_row) {
                            self.names.upsert(&target.library.id, target.scope, row.kind, target.generation).await;
                        }
                        entries
                    };
                    let candidates = entries.into_iter().filter_map(|entry| self.candidate(target.library, entry)).collect::<Vec<_>>();
                    self.process(target, candidates).await?;
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    if target.scope != "/" {
                        self.names.remove(&target.library.id, target.scope).await;
                    }
                }
                Err(error) => return Err(error.into()),
            }
        }
        self.index.sweep(&target.library.id, target.scope, target.generation, target.scoped).await?;
        self.names.sweep(&target.library.id, target.scope, target.generation).await;
        Ok(())
    }

    async fn walk(&self, target: &TimelineScan<'_>, root: PathBuf) -> Result<()> {
        let slot = self.slot(&target.library.id);
        let mut folders = vec![root];
        while let Some(folder) = folders.pop() {
            let _turn = slot.lock().await;
            let entries = {
                // The daemon's own changes take this lock to reach the name index, so what a folder looked like when it was listed is queued
                // before any change made after that, and an older listing never overwrites a newer change.
                let lock = self.lock(&target.library.id);
                let _guard = lock.lock().await;
                match self.entries(&folder).await {
                    Ok(entries) => {
                        if let Some(relative) = Self::relative(target.library, &folder) {
                            let rows = entries.iter().filter_map(Self::name_row).collect::<Vec<_>>();
                            self.names.replace_children(&target.library.id, &relative, &rows, target.generation).await;
                        }
                        entries
                    }
                    Err(error) => {
                        warn!(folder = %folder.display(), ?error, "timeline: cannot list folder");
                        // What is under a folder that could not be read is probably still there, so the sweep must not delete it.
                        if let Some(relative) = Self::relative(target.library, &folder) {
                            self.names.keep(&target.library.id, &relative, target.generation).await;
                        }
                        continue;
                    }
                }
            };
            for entry in &entries {
                if matches!(entry.detail, FsEntryDetail::Dir { .. }) && !Self::name(&entry.path).starts_with('.') {
                    folders.push(PathBuf::from(&entry.path));
                }
            }
            let candidates = entries.into_iter().filter_map(|entry| self.candidate(target.library, entry)).collect::<Vec<_>>();
            self.process(target, candidates).await?;
        }
        Ok(())
    }

    /// The direct children of a local folder. They are read through the storage's local driver, so that symbolic links are not followed, as elsewhere in the scan.
    async fn entries(&self, folder: &Path) -> Result<Vec<FsEntry>> {
        let nested = Self::nested(folder)?;
        let entries = self
            .storage
            .find_entries(&nested, false, IoScope::detached(WorkClass::Background))
            .await?
            .try_collect::<Vec<_>>()
            .await?;
        Ok(entries
            .into_iter()
            .map(|entry| FsEntry {
                path: entry.path.iter().next().unwrap_or_default().to_string(),
                meta: entry.meta,
                detail: entry.detail,
            })
            .collect())
    }

    /// What the name index holds for a direct child of a folder: every Entry that is not hidden.
    fn name_row(entry: &FsEntry) -> Option<NameRow> {
        let name = Self::name(&entry.path);
        if name.starts_with('.') {
            return None;
        }
        let kind = match &entry.detail {
            FsEntryDetail::Dir { .. } => NameKind::Folder,
            FsEntryDetail::File { archive: true } => NameKind::Archive,
            FsEntryDetail::File { archive: false } => match MediaKind::of_name(name).map(Self::kind) {
                Some(TimelineKind::Image) => NameKind::Image,
                Some(TimelineKind::Video) => NameKind::Video,
                None => NameKind::File,
            },
            FsEntryDetail::Link { .. } => NameKind::File,
        };
        Some(NameRow::new(name, kind))
    }

    fn candidate(&self, library: &LibraryConfig, entry: FsEntry) -> Option<Candidate> {
        let name = Self::name(&entry.path);
        if name.starts_with('.') {
            return None;
        }
        let content = match entry.detail {
            FsEntryDetail::File { archive: true } => CandidateKind::Archive,
            FsEntryDetail::File { archive: false } => CandidateKind::Media(MediaKind::of_name(name)?),
            _ => return None,
        };
        let local = PathBuf::from(&entry.path);
        let relative = Self::relative(library, &local)?;
        Some(Candidate {
            local,
            relative,
            size: entry.meta.len,
            modified: entry.meta.modified,
            readonly: entry.meta.readonly,
            content,
        })
    }

    /// Divides the candidates of a directory into those to read again and those whose generation alone is recorded, and writes `BATCH_SIZE` at a time.
    async fn process(&self, target: &TimelineScan<'_>, candidates: Vec<Candidate>) -> Result<()> {
        for chunk in candidates.chunks(BATCH_SIZE) {
            let paths = chunk.iter().map(|candidate| candidate.relative.clone()).collect::<Vec<_>>();
            let known = self.index.versions(&target.library.id, &paths).await?;
            let mut batch = TimelineBatch::default();
            let mut media = Vec::new();
            for candidate in chunk {
                let Some(version) = Self::listed_version(candidate).await else {
                    continue;
                };
                if known.get(&candidate.relative) == Some(&version) {
                    batch.touched.push(candidate.relative.clone());
                    if let TimelineFileVersion::Archive(identity) = &version {
                        self.skip_archive(target, candidate, identity).await?;
                    }
                    continue;
                }
                match candidate.content {
                    CandidateKind::Media(kind) => media.push((candidate, kind, version)),
                    CandidateKind::Archive => {
                        let TimelineFileVersion::Archive(identity) = version else {
                            continue;
                        };
                        self.read_archive(target, candidate, identity, ArchiveRead::Timeline).await?;
                    }
                }
            }

            let mut rows = Vec::with_capacity(media.len());
            for group in media.chunks(LOCAL_READS) {
                rows.extend(futures::future::join_all(group.iter().map(|(candidate, kind, version)| self.read_media(target.library, candidate, *kind, version))).await);
            }

            let lock = self.lock(&target.library.id);
            let _guard = lock.lock().await;
            for (candidate, version, row) in rows {
                // A file that changed while it was read is not written. The change itself, or the next aggregation, takes care of it.
                if Self::version(candidate).await.as_ref() != Some(&version) {
                    continue;
                }
                batch.replaced.push(candidate.relative.clone());
                batch.files.push((candidate.relative.clone(), version));
                batch.rows.extend(row);
            }
            if !batch.is_empty() {
                self.index.apply(&target.library.id, target.generation, &batch).await?;
            }
            target.progress.fetch_add(chunk.len() as u64, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Reads the timeline date of a local image or video and makes the row of its Entry.
    async fn read_media<'a>(
        &self,
        library: &LibraryConfig,
        candidate: &'a Candidate,
        kind: MediaKind,
        version: &TimelineFileVersion,
    ) -> (&'a Candidate, TimelineFileVersion, Option<TimelineRow>) {
        let file_name = self.rules.date(&self.zone, &library.id, &candidate.relative, Self::name(&candidate.relative));
        // A file whose name decided the date is not inspected for Exif or creation_time.
        let content = match file_name {
            Some(_) => None,
            None => self.content_date(kind, &candidate.local).await,
        };
        let row = TimelineDate::choose(&self.zone, file_name, content, candidate.modified, None).map(|date| TimelineRow {
            path: candidate.relative.clone(),
            file_path: candidate.relative.clone(),
            kind: Self::kind(kind),
            date,
            size: candidate.size,
            modified: candidate.modified,
            readonly: candidate.readonly,
        });
        (candidate, version.clone(), row)
    }

    /// The timeline skips this archive because its `ArchiveIdentity` is unchanged. The name index keeps what it holds under the archive when its
    /// record has the same identity, and otherwise, as after the name index is rebuilt, reads the archive for names alone.
    async fn skip_archive(&self, target: &TimelineScan<'_>, candidate: &Candidate, identity: &str) -> Result<()> {
        // An index that cannot be written or read would make every archive look unrecorded, and every aggregation read them all.
        if !self.names.is_serving() {
            return Ok(());
        }
        if self.names.archive_identity(&target.library.id, &candidate.relative).await.as_deref() == Some(identity) {
            self.names.keep(&target.library.id, &candidate.relative, target.generation).await;
            return Ok(());
        }
        self.read_archive(target, candidate, identity.to_string(), ArchiveRead::NamesOnly).await
    }

    /// Opens an archive, reads the images and videos in it and in its nested archives block by block, and replaces the rows of the archive.
    /// It also replaces the rows of the archive in the name index with the folders and Entries inside it that are not hidden.
    ///
    /// An archive that cannot be opened is recorded as one without Entries, and is not read again until it changes.
    ///
    /// For `ArchiveRead::NamesOnly`, only the nested archives down to `max_nested_depth` are extracted, and the timeline's rows are not touched.
    async fn read_archive(&self, target: &TimelineScan<'_>, candidate: &Candidate, identity: String, read: ArchiveRead) -> Result<()> {
        let for_timeline = read == ArchiveRead::Timeline;
        let file = (candidate.relative.clone(), TimelineFileVersion::Archive(identity.clone()));
        let local = candidate.local.to_string_lossy().into_owned();
        let mut names = ArchiveNames::default();
        let archive = match self.storage.open_archive(&local, IoScope::detached(WorkClass::Background)).await {
            Ok(archive) => archive,
            Err(error) => {
                debug!(archive = %local, ?error, "timeline: cannot open archive");
                if for_timeline {
                    let batch = TimelineBatch {
                        replaced: vec![candidate.relative.clone()],
                        files: vec![file],
                        ..Default::default()
                    };
                    if !self.commit_archive(target, candidate, &identity, &batch).await? {
                        return Ok(());
                    }
                }
                // An archive that cannot be opened is an Entry without contents in the name index.
                self.commit_archive_names(target, candidate, &identity, names).await?;
                return Ok(());
            }
        };

        let mut batch = TimelineBatch {
            replaced: vec![candidate.relative.clone()],
            ..Default::default()
        };
        let mut stack = vec![OpenArchive {
            archive,
            prefix: candidate.relative.clone(),
            fallback: candidate.modified,
            depth: 1,
        }];
        let max_depth = self.storage.archive_options().max_nested_depth;
        while let Some(open) = stack.pop() {
            let entries = open
                .archive
                .files()
                .into_iter()
                .filter(|entry| !Self::is_hidden(&entry.path))
                .map(|entry| (entry.path.clone(), entry))
                .collect::<HashMap<_, _>>();
            for entry in entries.values() {
                names.add(&open.prefix, entry);
            }
            let wanted = entries
                .values()
                .filter(|entry| (for_timeline && Self::archive_media(entry).is_some()) || (Self::is_archive(entry) && open.depth < max_depth))
                .map(|entry| entry.path.clone())
                .collect::<Vec<_>>();
            for group in open.archive.block_groups(wanted) {
                let files = match open.archive.extract_group(&group, self.extractions.clone(), IoScope::detached(WorkClass::Background)).await {
                    Ok(files) => files,
                    Err(error) if *error.kind() == crate::ErrorKind::SourceChanged => {
                        debug!(archive = %local, "timeline: archive changed while reading");
                        return Ok(());
                    }
                    Err(error) => {
                        debug!(archive = %local, ?error, "timeline: cannot extract archive block");
                        HashMap::new()
                    }
                };
                for path in group.paths() {
                    let Some(entry) = entries.get(path) else {
                        continue;
                    };
                    let relative = format!("{}/{}", open.prefix, entry.path);
                    if let Some(kind) = Self::archive_media(entry) {
                        let file_name = self.rules.date(&self.zone, &target.library.id, &relative, Self::name(&relative));
                        let content = match (file_name, files.get(path)) {
                            (Some(_), _) | (None, None) => None,
                            (None, Some(file)) => self.content_date(kind, file.path()).await,
                        };
                        if let Some(date) = TimelineDate::choose(&self.zone, file_name, content, entry.meta.modified, open.fallback) {
                            batch.rows.push(TimelineRow {
                                path: relative,
                                file_path: candidate.relative.clone(),
                                kind: Self::kind(kind),
                                date,
                                size: entry.meta.len,
                                modified: entry.meta.modified,
                                readonly: true,
                            });
                        }
                        target.progress.fetch_add(1, Ordering::Relaxed);
                    } else if let Some(source) = files.get(path) {
                        match open.archive.open_inner(path, source.clone(), IoScope::detached(WorkClass::Background)).await {
                            Ok(inner) => stack.push(OpenArchive {
                                archive: inner,
                                prefix: relative,
                                fallback: entry.meta.modified.or(open.fallback),
                                depth: open.depth + 1,
                            }),
                            Err(error) => debug!(archive = %relative, ?error, "timeline: cannot open nested archive"),
                        }
                    }
                }
                if batch.rows.len() >= BATCH_SIZE {
                    // The rows published on the way belong to a file row too, which says that the archive is unfinished.
                    // After an interruption, the next aggregation therefore reads the archive again or sweeps its rows.
                    batch.files.push((candidate.relative.clone(), TimelineFileVersion::UnfinishedArchive));
                    if !self.commit_archive(target, candidate, &identity, &batch).await? {
                        return Ok(());
                    }
                    batch = TimelineBatch::default();
                }
            }
        }
        if for_timeline {
            batch.files.push(file);
            if !self.commit_archive(target, candidate, &identity, &batch).await? {
                return Ok(());
            }
        }
        self.commit_archive_names(target, candidate, &identity, names).await
    }

    /// Writes what is inside an archive to the name index with its record, after the timeline's rows of the archive are written.
    /// Nothing is written when the archive changed since it was read, so its record stays missing or old and the next aggregation reads it again.
    async fn commit_archive_names(&self, target: &TimelineScan<'_>, candidate: &Candidate, identity: &str, names: ArchiveNames) -> Result<()> {
        let lock = self.lock(&target.library.id);
        let _guard = lock.lock().await;
        if Self::version(candidate).await != Some(TimelineFileVersion::Archive(identity.to_string())) {
            return Ok(());
        }
        self.names
            .replace_archive(&target.library.id, &candidate.relative, identity, &names.into_folders(), target.generation)
            .await;
        Ok(())
    }

    /// Writes the rows of an archive. It writes nothing and returns `false` when the archive has changed since its reading began.
    async fn commit_archive(&self, target: &TimelineScan<'_>, candidate: &Candidate, identity: &str, batch: &TimelineBatch) -> Result<bool> {
        let lock = self.lock(&target.library.id);
        let _guard = lock.lock().await;
        if Self::version(candidate).await != Some(TimelineFileVersion::Archive(identity.to_string())) {
            return Ok(false);
        }
        self.index.apply(&target.library.id, target.generation, batch).await?;
        Ok(true)
    }

    /// The date the image was taken at or the `creation_time`, read from the contents, or `None` when it cannot be read.
    async fn content_date(&self, kind: MediaKind, file: &Path) -> Option<TimelineDate> {
        match kind {
            MediaKind::Image | MediaKind::FfmpegImage | MediaKind::HeifImage => {
                let path = file.to_path_buf();
                let exif = self
                    .io_pools
                    .files()
                    .acquire(IoScope::detached(WorkClass::Background))
                    .await
                    .ok()?
                    .run_blocking(move || ImageInspector::read_exif(&path))
                    .await
                    .ok()?;
                exif.taken_at.as_deref().and_then(TimelineDate::from_exif)
            }
            MediaKind::Video => {
                let background = self.io_pools.files().acquire(IoScope::detached(WorkClass::Background)).await.ok()?;
                let permit = self.probes.clone().acquire_owned().await.ok()?;
                let ffprobe = self.ffprobe.clone();
                let path = file.to_path_buf();
                let result = background
                    .run_with(permit, async move { ffprobe.probe_creation_time(&path, WorkClass::Background).await })
                    .await
                    .ok()?;
                match result {
                    Ok(time) => time.and_then(|time| TimelineDate::from_creation_time(&self.zone, time)),
                    Err(error) => {
                        debug!(file = %file.display(), ?error, "timeline: cannot probe creation_time");
                        None
                    }
                }
            }
        }
    }

    /// The version of a file from what the scan found. An archive is examined again to compute its `ArchiveIdentity`.
    async fn listed_version(candidate: &Candidate) -> Option<TimelineFileVersion> {
        match candidate.content {
            CandidateKind::Media(_) => Some(TimelineFileVersion::Media {
                size: candidate.size,
                modified_ns: Self::nanos(candidate.modified),
            }),
            CandidateKind::Archive => Self::version(candidate).await,
        }
    }

    /// The version of the file as it is now, or `None` when the file is gone.
    async fn version(candidate: &Candidate) -> Option<TimelineFileVersion> {
        Self::file_version(&candidate.local, matches!(candidate.content, CandidateKind::Archive)).await
    }

    async fn file_version(local: &Path, archive: bool) -> Option<TimelineFileVersion> {
        let meta = tokio::fs::metadata(local).await.ok()?;
        if !meta.is_file() {
            return None;
        }
        if archive {
            let fingerprint = SourceFingerprint::read(local).await.ok()?;
            return Some(TimelineFileVersion::Archive(ArchiveIdentity::from_local(&local.to_string_lossy(), &fingerprint).to_hex()));
        }
        Some(TimelineFileVersion::Media {
            size: meta.len(),
            modified_ns: Self::nanos(meta.modified().ok().and_then(|time| Timestamp::try_from(time).ok())),
        })
    }

    /// A filesystem without modification times gives 0.
    fn nanos(time: Option<Timestamp>) -> i64 {
        time.and_then(|time| i64::try_from(time.as_nanosecond()).ok()).unwrap_or(0)
    }

    fn archive_media(entry: &FsEntry) -> Option<MediaKind> {
        match entry.detail {
            FsEntryDetail::File { archive: false } => MediaKind::of_name(Self::name(&entry.path)),
            _ => None,
        }
    }

    fn is_archive(entry: &FsEntry) -> bool {
        matches!(entry.detail, FsEntryDetail::File { archive: true })
    }

    fn kind(kind: MediaKind) -> TimelineKind {
        match kind {
            MediaKind::Image | MediaKind::FfmpegImage | MediaKind::HeifImage => TimelineKind::Image,
            MediaKind::Video => TimelineKind::Video,
        }
    }

    /// The last segment of the path.
    fn name(path: &str) -> &str {
        path.rsplit(['/', '\\']).next().unwrap_or_default()
    }

    /// Whether a segment of the path begins with `.`.
    fn is_hidden(path: &str) -> bool {
        path.split('/').any(|segment| segment.starts_with('.') && segment != "." && segment != "..")
    }

    fn local_path(library: &LibraryConfig, relative: &str) -> PathBuf {
        let mut path = library.path.clone();
        for segment in relative.split('/').filter(|segment| !segment.is_empty()) {
            path.push(segment);
        }
        path
    }

    fn relative(library: &LibraryConfig, local: &Path) -> Option<String> {
        let relative = local.strip_prefix(&library.path).ok()?;
        let segments = relative.iter().map(|segment| segment.to_str()).collect::<Option<Vec<_>>>()?;
        Some(format!("/{}", segments.join("/")))
    }

    fn nested(path: &Path) -> Result<NestedPathBuf> {
        let mut nested = NestedPathBuf::new();
        nested
            .push_str(path.to_str().ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_message("path is not UTF-8"))?)
            .map_err(|error| Error::from_error(error, ErrorKind::InvalidInput))?;
        Ok(nested)
    }
}

#[cfg(test)]
mod tests {
    use rand::{SeedableRng as _, rngs::ChaCha20Rng};
    use testresult::TestResult;

    use omnius_core_base::{clock::ClockUtc, tsid::TsidProviderImpl};

    use crate::core::nfs::driver::{archive::ArchiveRuntime, local::FileStorageLocal};

    use super::*;

    /// Turns a wait that would never end into a failure of the test.
    const HANG: std::time::Duration = std::time::Duration::from_secs(30);

    /// Expects `work` to wait while many Foreground listings of `folder` end. They do not need the slot that the test holds,
    /// so work that did not need it either would end among them.
    async fn assert_waits<T>(storage: &StorageService, folder: &Path, mut work: impl Future<Output = T> + Unpin) -> TestResult {
        let nested = TimelineScanner::nested(folder)?;
        for _ in 0..50 {
            let listing = async {
                storage
                    .find_entries(&nested, false, IoScope::detached(WorkClass::Foreground))
                    .await?
                    .try_collect::<Vec<_>>()
                    .await
            };
            tokio::select! {
                biased;
                _ = &mut work => return Err("the work ended without the slot".into()),
                listed = tokio::time::timeout(HANG, listing) => assert!(!listed??.is_empty()),
            }
        }
        Ok(())
    }

    /// Concurrency: scans must not take the slots of requests in the foreground. The test holds a slot of the I/O pools.
    #[tokio::test]
    async fn exif_reads_and_probes_share_the_background_budget() -> TestResult {
        let dir = tempfile::tempdir()?;
        let io_pools = Arc::new(IoPools::default());
        let tsid = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16)));
        let storage = Arc::new(StorageService::new(
            Arc::new(FileStorageLocal::new(tsid, io_pools.clone())),
            Arc::new(ArchiveRuntime::new(Default::default(), io_pools.clone())?),
        ));
        let index = Arc::new(TimelineIndex::open(&dir.path().join("timeline")).await?);
        let scanner = TimelineScanner::new(
            ScanResources {
                storage: storage.clone(),
                // A missing executable is a deterministic failed probe after admission.
                ffprobe: Ffprobe::new(dir.path().join("absent-ffprobe"), std::time::Duration::from_secs(1)),
                io_pools: io_pools.clone(),
            },
            index,
            Arc::new(NameIndex::disabled()),
            TimelineZone::new(Some("UTC"))?,
            DateRules::new(&[], &[])?,
            ScanLimits { extractions: 1, probes: 1 },
        );
        let file = dir.path().join("image.jpg");
        std::fs::write(&file, b"invalid image")?;
        let held = io_pools.files().acquire(IoScope::detached(WorkClass::Background)).await?;
        let exif = scanner.content_date(MediaKind::Image, &file);
        tokio::pin!(exif);
        assert_waits(&storage, dir.path(), &mut exif).await?;
        drop(held);
        assert!(tokio::time::timeout(HANG, exif).await?.is_none());
        let probe_slot = scanner.probes.acquire().await?;
        let probe = scanner.content_date(MediaKind::Video, &file);
        tokio::pin!(probe);
        assert_waits(&storage, dir.path(), &mut probe).await?;
        assert!(io_pools.try_probe().is_none());
        drop(probe_slot);
        assert!(tokio::time::timeout(HANG, probe).await?.is_none());
        Ok(())
    }

    /// Concurrency: the listing of a scan must wait for a background slot. The test holds it.
    #[tokio::test]
    async fn a_local_listing_runs_on_the_background_budget() -> TestResult {
        let dir = tempfile::tempdir()?;
        let folder = dir.path().join("photos");
        std::fs::create_dir(&folder)?;
        std::fs::write(folder.join("a.jpg"), b"")?;
        let io_pools = Arc::new(IoPools::default());
        let tsid = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16)));
        let storage = Arc::new(StorageService::new(
            Arc::new(FileStorageLocal::new(tsid, io_pools.clone())),
            Arc::new(ArchiveRuntime::new(Default::default(), io_pools.clone())?),
        ));
        let index = Arc::new(TimelineIndex::open(&dir.path().join("timeline")).await?);
        let scanner = TimelineScanner::new(
            ScanResources {
                storage: storage.clone(),
                ffprobe: Ffprobe::new("ffprobe".into(), std::time::Duration::from_secs(1)),
                io_pools: io_pools.clone(),
            },
            index,
            Arc::new(NameIndex::disabled()),
            TimelineZone::new(Some("UTC"))?,
            DateRules::new(&[], &[])?,
            ScanLimits { extractions: 1, probes: 1 },
        );

        let held = io_pools.files().acquire(IoScope::detached(WorkClass::Background)).await?;
        let entries = scanner.entries(&folder);
        tokio::pin!(entries);
        assert_waits(&storage, &folder, &mut entries).await?;
        drop(held);
        let entries = tokio::time::timeout(HANG, entries).await??;
        assert!(entries.iter().any(|entry| entry.path.ends_with("a.jpg")), "the listing ends once it has the slot");
        Ok(())
    }
}
