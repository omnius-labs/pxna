use omnius_pxna_engine::service::WorkClass;
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
};

use chrono::{Duration, Utc};
use futures::StreamExt as _;
use omnius_core_base::tsid::TsidProvider;
use omnius_pxna_engine::{
    model::FsEntryDetail,
    service::{ConflictPolicy, MoveStart, Publish, ResolvedStoragePath},
};
use omnius_pxna_interface::{models, types::Nullable};
use tokio_util::sync::CancellationToken;

use crate::{
    error::ApiError,
    prelude::*,
    service::{library::LibraryRelativePath, listing::ListingInvalidation, mutation::LibraryMutation, timeline::ScanHandle},
};

struct OperationRecord {
    model: models::Operation,
    cancel: CancellationToken,
    changes: Arc<Mutex<ListingInvalidation>>,
    /// The progress of the timeline scan that a `timelineScan` follows, which identifies the scan.
    scan: Option<Arc<std::sync::atomic::AtomicU64>>,
}

struct Transfer {
    src_library: String,
    dst_library: String,
    pairs: Vec<TransferPair>,
    moving: bool,
    conflict: ConflictPolicy,
    swept: Mutex<HashSet<PathBuf>>,
    changes: Arc<Mutex<ListingInvalidation>>,
}

/// One source and where it goes. `folder` is the face the source was named with.
struct TransferPair {
    src: String,
    dst: String,
    folder: bool,
}

/// ツリーを単件操作へ分解し、部分結果と協調キャンセルを所有する。
pub struct OperationService {
    mutation: Arc<LibraryMutation>,
    ids: Arc<Mutex<dyn TsidProvider + Send + Sync>>,
    operations: Mutex<HashMap<String, Arc<Mutex<OperationRecord>>>>,
    permits: Arc<tokio::sync::Semaphore>,
}

impl OperationService {
    pub fn new(mutation: Arc<LibraryMutation>, ids: Arc<Mutex<dyn TsidProvider + Send + Sync>>) -> Arc<Self> {
        let service = Arc::new(Self {
            mutation,
            ids,
            operations: Mutex::new(HashMap::new()),
            permits: Arc::new(tokio::sync::Semaphore::new(4)),
        });
        let weak = Arc::downgrade(&service);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
            loop {
                interval.tick().await;
                let Some(service) = weak.upgrade() else {
                    break;
                };
                service.reap();
            }
        });
        service
    }

    /// Whether an Entry named with `view` is a folder: a folder or an archive's root. Any other view is the file.
    fn is_folder(view: Option<models::EntryView>) -> bool {
        view == Some(models::EntryView::Folder)
    }

    /// The one Library of the given Entries. Sources in several Libraries are not accepted.
    fn one_library(refs: &[models::EntryRef]) -> Result<&str> {
        let first = refs.first().ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_message("name at least one Entry"))?;
        if refs.iter().any(|entry| entry.library_id != first.library_id) {
            return Err(Error::new(ErrorKind::InvalidInput).with_message("the Entries must be in one Library"));
        }
        Ok(&first.library_id)
    }

    pub fn get(&self, id: &str) -> Result<models::Operation> {
        self.reap();
        Ok(self.record(id)?.lock().model.clone())
    }

    pub fn list(&self) -> Vec<models::Operation> {
        self.reap();
        let mut operations = self.operations.lock().values().map(|record| record.lock().model.clone()).collect::<Vec<_>>();
        operations.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| a.id.cmp(&b.id)));
        operations
    }

    pub fn cancel(&self, id: &str) -> Result<models::Operation> {
        let record = self.record(id)?;
        let mut record = record.lock();
        // A timeline scan runs to its end, so cancelling it answers its state.
        if record.model.kind == models::OperationKind::TimelineScan {
            return Ok(record.model.clone());
        }
        if matches!(record.model.status, models::OperationStatus::Pending | models::OperationStatus::Running) {
            record.cancel.cancel();
            if record.model.status == models::OperationStatus::Pending {
                record.model.status = models::OperationStatus::Cancelled;
                record.model.finished_at = Some(Nullable::Present(Utc::now()));
            }
        }
        Ok(record.model.clone())
    }

    pub async fn copy(self: &Arc<Self>, request: &models::EntryTransferRequest) -> Result<models::Operation> {
        let transfer = self.prepare(request, false).await?;
        Ok(self.start_transfer(transfer))
    }

    /// One source moving within its Library is renamed before the response, so its Operation is already terminal.
    pub async fn move_entries(self: &Arc<Self>, request: &models::EntryTransferRequest) -> Result<models::Operation> {
        let transfer = self.prepare(request, true).await?;
        if transfer.pairs.len() != 1 || transfer.src_library != transfer.dst_library {
            return Ok(self.start_transfer(transfer));
        }
        let record = self.transfer_record(&transfer);
        let service = self.clone();
        // A rename that has started finishes even when the client disconnects, so the rest of the change runs to its end with it.
        LibraryMutation::run_to_completion(async move {
            // The Operation is listed from here, so a cancel can come in before it starts.
            if Self::begin(&record) {
                let pair = &transfer.pairs[0];
                match service.rename(&transfer, pair, &record).await {
                    Ok(entries) => record.lock().model.result_entries.get_or_insert_with(Vec::new).extend(entries),
                    Err(error) => Self::failure(&record, &pair.src, error),
                }
            }
            service.finish(&record).await;
            Ok(record.lock().model.clone())
        })
        .await
    }

    /// A metadata-only rename of one source within its Library. An `overwrite` onto a folder of the same name merges into it by renaming each child.
    async fn rename(&self, transfer: &Transfer, pair: &TransferPair, record: &Arc<Mutex<OperationRecord>>) -> Result<Vec<models::FileSystemEntry>> {
        let library = &transfer.src_library;
        let source = self.mutation.source(library, &pair.src, pair.folder, true).await?;
        let destination = self.mutation.destination(library, &pair.dst, false).await?;
        let merge = pair.folder
            && transfer.conflict == ConflictPolicy::Overwrite
            && tokio::fs::symlink_metadata(LibraryMutation::local(&destination)?).await.is_ok_and(|meta| meta.is_dir());
        if merge {
            let mut result = self
                .transfer_entry(
                    transfer,
                    source,
                    pair.src.clone(),
                    LibraryMutation::local(&destination)?.to_path_buf(),
                    Some(record.clone()),
                )
                .await?;
            result.truncate(1);
            return Ok(result);
        }
        match self.mutation.storage.rename(source.path(), &destination, transfer.conflict).await? {
            Publish::Published { dst } => {
                let dst = LibraryMutation::nested(Path::new(&dst))?;
                let published = self.mutation.relative(library, &dst)?;
                self.mutation.renamed(library, &pair.src, &published).await;
                // 衝突で別名になったときは、実際の宛先も変更として知らせ、判定し直させる。
                transfer.changes.lock().include_entry(library, &published)?;
                Self::processed(Some(record));
                Ok(vec![self.mutation.entry(library, &dst).await?])
            }
            Publish::Skipped => {
                Self::skipped(Some(record));
                Ok(Vec::new())
            }
        }
    }

    /// One file, or folders without `recursive`, are deleted before the response; anything else runs in the background.
    pub async fn delete_entries(self: &Arc<Self>, request: &models::EntryDeleteRequest) -> Result<models::Operation> {
        let library = Self::one_library(&request.targets)?.to_string();
        let recursive = request.recursive.unwrap_or(false);
        self.mutation.library(&library, true)?;
        let mut targets = Vec::new();
        for target in &request.targets {
            let folder = Self::is_folder(target.view);
            let source = self.mutation.source(&library, &target.path, folder, true).await?;
            // A folder that is not empty needs `recursive`, which is checked before anything is deleted.
            if folder && !recursive && source.find_entries(false, WorkClass::Foreground).await?.next().await.is_some() {
                return Err(Error::new(ErrorKind::InvalidInput).with_message("folder is not empty; recursive=true is required"));
            }
            targets.push((target.path.clone(), folder));
        }
        let record = self.create(&library, models::OperationKind::Delete);
        for (path, _) in &targets {
            record.lock().changes.lock().include_entry(&library, path)?;
        }
        let files = targets.iter().filter(|(_, folder)| !folder).count();
        let trees = recursive && targets.iter().any(|(_, folder)| *folder);
        if files <= 1 && !trees {
            let service = self.clone();
            // A deletion that has started finishes even when the client disconnects, so the rest of the change runs to its end with it.
            return LibraryMutation::run_to_completion(async move {
                if Self::begin(&record) {
                    for (path, folder) in &targets {
                        // Several empty folders can be deleted here, and a cancel stops before the next one.
                        if Self::check_cancel(Some(&record)).is_err() {
                            break;
                        }
                        match service.mutation.delete(&library, path, *folder).await {
                            Ok(()) => Self::processed(Some(&record)),
                            Err(error) => Self::failure(&record, path, error),
                        }
                    }
                }
                service.finish(&record).await;
                Ok(record.lock().model.clone())
            })
            .await;
        }
        let model = record.lock().model.clone();
        let service = self.clone();
        tokio::spawn(async move {
            let cancel = record.lock().cancel.clone();
            let permit = tokio::select! { permit = service.permits.clone().acquire_owned() => permit.ok(), _ = cancel.cancelled() => None };
            if permit.is_none() || !Self::begin(&record) {
                service.finish(&record).await;
                return;
            }
            for (path, folder) in targets {
                if cancel.is_cancelled() {
                    break;
                }
                let result = async {
                    if folder && !recursive {
                        service.mutation.delete(&library, &path, true).await?;
                        Self::processed(Some(&record));
                        return Ok(());
                    }
                    let source = service.mutation.source(&library, &path, folder, true).await?;
                    service.delete_tree(&library, source, &path, &record).await
                }
                .await;
                if let Err(error) = result {
                    Self::failure(&record, &path, error);
                }
            }
            service.finish(&record).await;
        });
        Ok(model)
    }

    /// An Operation that follows a timeline scan of `library`. A scan that an Operation already follows answers that Operation.
    pub fn follow_scan(self: &Arc<Self>, library: &str, scan: ScanHandle) -> models::Operation {
        self.reap();
        let followed = self.operations.lock().values().find_map(|record| {
            let record = record.lock();
            record
                .scan
                .as_ref()
                .is_some_and(|progress| Arc::ptr_eq(progress, &scan.progress))
                .then(|| record.model.clone())
        });
        if let Some(model) = followed {
            return model;
        }
        let record = self.create(library, models::OperationKind::TimelineScan);
        let model = {
            let mut record = record.lock();
            record.scan = Some(scan.progress.clone());
            record.model.status = models::OperationStatus::Running;
            record.model.clone()
        };
        tokio::spawn(async move {
            let ScanHandle { progress, mut finished } = scan;
            let outcome = loop {
                record.lock().model.processed_count = progress.load(std::sync::atomic::Ordering::Relaxed);
                if let Some(outcome) = finished.borrow_and_update().clone() {
                    break outcome;
                }
                tokio::select! {
                    changed = finished.changed() => if changed.is_err() { break Err("the scan ended without a result".to_string()) },
                    _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
                }
            };
            let mut record = record.lock();
            record.model.processed_count = progress.load(std::sync::atomic::Ordering::Relaxed);
            record.model.status = match outcome {
                Ok(()) => models::OperationStatus::Succeeded,
                Err(message) => {
                    let mut failure = models::OperationFailure::new("/".to_string(), models::ErrorKind::InternalServerError);
                    failure.message = Some(message);
                    record.model.failed_entries.push(failure);
                    models::OperationStatus::Failed
                }
            };
            record.model.finished_at = Some(Nullable::Present(Utc::now()));
        });
        model
    }

    async fn prepare(&self, request: &models::EntryTransferRequest, moving: bool) -> Result<Transfer> {
        let library = Self::one_library(&request.sources)?;
        self.mutation.library(library, moving)?;
        let destination = &request.destination;
        let dst_library = destination.library_id.as_str();
        self.mutation.library(dst_library, true)?;
        let conflict = LibraryMutation::conflict(request.conflict);
        if destination.path.is_some() == destination.folder_path.is_some() || (destination.path.is_some() && request.sources.len() != 1) {
            return Err(Error::new(ErrorKind::InvalidInput).with_message("choose path for one source or folderPath"));
        }
        let mut pairs = Vec::new();
        for src in &request.sources {
            let folder = Self::is_folder(src.view);
            let relative = LibraryRelativePath::parse(&src.path)?;
            if relative.segments().is_empty() {
                return Err(Error::new(ErrorKind::InvalidInput).with_message("cannot transfer the library root"));
            }
            let src_path = format!("/{}", relative.segments().join("/"));
            let dst = match &destination.path {
                Some(path) => path.clone(),
                None => format!(
                    "{}/{}",
                    destination.folder_path.as_deref().unwrap_or_default().trim_end_matches('/'),
                    relative.segments().last().unwrap()
                ),
            };
            let dst = self.mutation.destination(dst_library, &dst, false).await?;
            let dst_path = self.mutation.relative(dst_library, &dst)?;
            let source = self.mutation.source(library, &src_path, folder, moving).await?;
            if source.path().rank() == 0 {
                let source_path = Path::new(source.path().iter().next().unwrap_or_default());
                let source_canonical = tokio::fs::canonicalize(source_path).await.map_err(LibraryMutation::io_error)?;
                let dst_local = LibraryMutation::local(&dst)?;
                let dst_canonical = match tokio::fs::canonicalize(dst_local).await {
                    Ok(path) => path,
                    Err(_) => tokio::fs::canonicalize(dst_local.parent().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?)
                        .await
                        .map_err(LibraryMutation::io_error)?
                        .join(dst_local.file_name().unwrap_or_default()),
                };
                let same = dst_canonical == source_canonical;
                let duplicate = same && !moving && conflict == ConflictPolicy::Rename;
                // 別名候補は宛先の親に作る。ソース配下の symlink 経由でも自己配下へ作らない。
                let parent_inside_source = folder
                    && tokio::fs::canonicalize(dst_local.parent().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?)
                        .await
                        .map_err(LibraryMutation::io_error)?
                        .starts_with(&source_canonical);
                if (same && !duplicate) || (folder && !same && dst_canonical.starts_with(&source_canonical)) || parent_inside_source {
                    return Err(Error::new(ErrorKind::InvalidInput).with_message("destination cannot be the source or a descendant"));
                }
            }
            pairs.push(TransferPair {
                src: src_path,
                dst: dst_path,
                folder,
            });
        }
        let mut changes = ListingInvalidation::default();
        for pair in &pairs {
            changes.include_entry(library, &pair.src)?;
            changes.include_entry(dst_library, &pair.dst)?;
        }
        Ok(Transfer {
            src_library: library.to_string(),
            dst_library: dst_library.to_string(),
            pairs,
            moving,
            conflict,
            swept: Mutex::new(HashSet::new()),
            changes: Arc::new(Mutex::new(changes)),
        })
    }

    fn transfer_record(&self, transfer: &Transfer) -> Arc<Mutex<OperationRecord>> {
        let kind = if transfer.moving { models::OperationKind::Move } else { models::OperationKind::Copy };
        let record = self.create(&transfer.src_library, kind);
        {
            let mut record = record.lock();
            record.changes = transfer.changes.clone();
            record.model.destination_library_id = Some(transfer.dst_library.clone());
            record.model.result_entries = Some(Vec::new());
        }
        record
    }

    fn start_transfer(self: &Arc<Self>, transfer: Transfer) -> models::Operation {
        let record = self.transfer_record(&transfer);
        let model = record.lock().model.clone();
        let service = self.clone();
        tokio::spawn(async move {
            let cancel = record.lock().cancel.clone();
            let permit = tokio::select! { permit = service.permits.clone().acquire_owned() => permit.ok(), _ = cancel.cancelled() => None };
            if permit.is_none() || !Self::begin(&record) {
                service.finish(&record).await;
                return;
            }
            for pair in &transfer.pairs {
                if cancel.is_cancelled() {
                    break;
                }
                let result = async {
                    let source = service.mutation.source(&transfer.src_library, &pair.src, pair.folder, transfer.moving).await?;
                    let dst = service.mutation.destination(&transfer.dst_library, &pair.dst, false).await?;
                    service
                        .transfer_entry(&transfer, source, pair.src.clone(), LibraryMutation::local(&dst)?.to_path_buf(), Some(record.clone()))
                        .await
                }
                .await;
                match result {
                    Ok(entries) => record.lock().model.result_entries.get_or_insert_with(Vec::new).extend(entries),
                    Err(error) => Self::failure(&record, &pair.src, error),
                }
            }
            service.finish(&record).await;
        });
        model
    }

    fn transfer_entry<'a>(
        &'a self,
        transfer: &'a Transfer,
        source: ResolvedStoragePath,
        relative: String,
        destination: PathBuf,
        progress: Option<Arc<Mutex<OperationRecord>>>,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<models::FileSystemEntry>>> + Send + 'a>> {
        Box::pin(async move {
            Self::check_cancel(progress.as_ref())?;
            // 実行中に親が差し替わっても、各エントリを置く前に再度境界を検査する。
            let dst_relative = self.mutation.relative(&transfer.dst_library, &LibraryMutation::nested(&destination)?)?;
            {
                let mut changes = transfer.changes.lock();
                changes.include_entry(&transfer.src_library, &relative)?;
                changes.include_entry(&transfer.dst_library, &dst_relative)?;
            }
            self.mutation.destination(&transfer.dst_library, &dst_relative, false).await?;
            let entry = source.get_entry(WorkClass::Foreground).await?;
            if matches!(entry.detail, FsEntryDetail::Dir { .. }) {
                let Some((destination, merged)) = self
                    .directory(&transfer.dst_library, &destination, transfer.conflict, progress.as_ref(), &transfer.changes)
                    .await?
                else {
                    Self::skipped(progress.as_ref());
                    return Ok(Vec::new());
                };
                let published = self.mutation.relative(&transfer.dst_library, &LibraryMutation::nested(&destination)?)?;
                if transfer.moving && !merged {
                    self.mutation.folder_created(&transfer.dst_library, &published).await;
                }
                let results = vec![self.mutation.entry(&transfer.dst_library, &LibraryMutation::nested(&destination)?).await?];
                Self::processed(progress.as_ref());
                for (child_relative, child) in self.children(&source, &relative).await? {
                    Self::check_cancel(progress.as_ref())?;
                    let result = async {
                        let child = child?;
                        let name = child.path().file_name().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
                        self.transfer_entry(transfer, child.clone(), child_relative.clone(), destination.join(name), progress.clone())
                            .await
                    }
                    .await;
                    match result {
                        Ok(_) => {}
                        Err(error) if *error.kind() == ErrorKind::Cancelled => return Err(error),
                        Err(error) => match &progress {
                            Some(record) => Self::failure(record, &child_relative, error),
                            None => return Err(error),
                        },
                    }
                }
                if transfer.moving {
                    // skip や個別失敗で残ったソースは保持する。
                    let mut remaining = source.find_entries(false, WorkClass::Foreground).await?;
                    if remaining.next().await.is_none() {
                        self.mutation.storage.remove_dir(source.path()).await?;
                        self.mutation.folder_left(&transfer.src_library, &relative, &transfer.dst_library, &published).await;
                    }
                }
                Ok(results)
            } else if matches!(entry.detail, FsEntryDetail::File { .. }) {
                let dst = LibraryMutation::nested(&destination)?;
                if transfer.conflict == ConflictPolicy::Overwrite && tokio::fs::symlink_metadata(&destination).await.is_ok_and(|meta| meta.is_dir()) {
                    self.remove_destination(&transfer.dst_library, &destination, progress.as_ref(), &transfer.changes).await?;
                }
                let parent = destination.parent().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
                let sweep = transfer.swept.lock().insert(parent.to_path_buf());
                if sweep {
                    self.mutation.storage.sweep_staging(&LibraryMutation::nested(parent)?).await?;
                }
                // A cancel stops only the copy of the content. Making the staging file and publishing run to their end,
                // so a cancel leaves no staging file behind and no published file whose changes are not applied.
                let storage = &self.mutation.storage;
                let published = if transfer.moving && transfer.src_library == transfer.dst_library {
                    storage.rename(source.path(), &dst, transfer.conflict).await?
                } else if transfer.moving {
                    match storage.begin_move(source.path(), &dst, transfer.conflict).await? {
                        MoveStart::Moved(published) => published,
                        MoveStart::Copy(mut staging) => {
                            Self::unless_cancelled(progress.as_ref(), storage.copy_into(source.path(), &mut staging)).await?;
                            storage.finish_move(staging, source.path(), &dst, transfer.conflict).await?
                        }
                    }
                } else {
                    let mut staging = storage.staging_for(&dst).await?;
                    Self::unless_cancelled(progress.as_ref(), storage.copy_into(source.path(), &mut staging)).await?;
                    storage.publish(staging, &dst, transfer.conflict).await?
                };
                match published {
                    Publish::Published { dst } => {
                        // 同じ Library の中の移動は、公開された宛先へタイムラインの行を付け替える。別名で公開されたときも、実際の宛先を使う。
                        let published = self.mutation.relative(&transfer.dst_library, &LibraryMutation::nested(Path::new(&dst))?)?;
                        // 別名で公開されたときは、実際に公開した path を変更として知らせる。
                        transfer.changes.lock().include_entry(&transfer.dst_library, &published)?;
                        if transfer.moving && transfer.src_library == transfer.dst_library {
                            self.mutation.renamed(&transfer.src_library, &relative, &published).await;
                        } else if transfer.moving {
                            self.mutation.moved_across(&transfer.src_library, &relative, &transfer.dst_library, &published).await;
                        }
                        Self::processed(progress.as_ref());
                        Ok(vec![self.mutation.entry(&transfer.dst_library, &LibraryMutation::nested(Path::new(&dst))?).await?])
                    }
                    Publish::Skipped => {
                        Self::skipped(progress.as_ref());
                        Ok(Vec::new())
                    }
                }
            } else {
                Err(Error::new(ErrorKind::UnsupportedType).with_message("symbolic links cannot be traversed"))
            }
        })
    }

    /// The folder the entries go into, and whether it already existed and they are merged into it. `None` skips the folder.
    async fn directory(
        &self,
        library: &str,
        destination: &Path,
        conflict: ConflictPolicy,
        progress: Option<&Arc<Mutex<OperationRecord>>>,
        changes: &Mutex<ListingInvalidation>,
    ) -> Result<Option<(PathBuf, bool)>> {
        if let Ok(meta) = tokio::fs::symlink_metadata(destination).await {
            match conflict {
                ConflictPolicy::Fail => return Err(Error::new(ErrorKind::AlreadyExists).with_message("destination already exists")),
                ConflictPolicy::Skip => return Ok(None),
                ConflictPolicy::Overwrite if meta.is_dir() => return Ok(Some((destination.to_path_buf(), true))),
                ConflictPolicy::Overwrite => {
                    self.remove_destination(library, destination, progress, changes).await?;
                }
                ConflictPolicy::Rename => {}
            }
        }
        for index in 0..=10_000 {
            let candidate = if index == 0 {
                destination.to_path_buf()
            } else {
                let name = destination.file_name().and_then(|name| name.to_str()).ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
                destination.with_file_name(format!("{name} ({index})"))
            };
            match tokio::fs::create_dir(&candidate).await {
                Ok(()) => return Ok(Some((candidate, false))),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && conflict == ConflictPolicy::Rename => {}
                Err(error) => return Err(LibraryMutation::io_error(error)),
            }
        }
        Err(Error::new(ErrorKind::LimitExceeded).with_message("no available destination name"))
    }

    fn remove_destination<'a>(
        &'a self,
        library: &'a str,
        path: &'a Path,
        progress: Option<&'a Arc<Mutex<OperationRecord>>>,
        changes: &'a Mutex<ListingInvalidation>,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
        Box::pin(async move {
            Self::check_cancel(progress)?;
            let relative = self.mutation.relative(library, &LibraryMutation::nested(path)?)?;
            changes.lock().include_entry(library, &relative)?;
            let meta = tokio::fs::symlink_metadata(path).await.map_err(LibraryMutation::io_error)?;
            if meta.is_symlink() {
                return Err(Error::new(ErrorKind::ReadOnly).with_message("cannot overwrite a symbolic link"));
            }
            if meta.is_dir() {
                let mut entries = tokio::fs::read_dir(path).await.map_err(LibraryMutation::io_error)?;
                while let Some(entry) = entries.next_entry().await.map_err(LibraryMutation::io_error)? {
                    self.remove_destination(library, &entry.path(), progress, changes).await?;
                }
                self.mutation.storage.remove_dir(&LibraryMutation::nested(path)?).await?;
            } else {
                self.mutation.storage.remove_file(&LibraryMutation::nested(path)?).await?;
            }
            Ok(())
        })
    }

    async fn children(&self, source: &ResolvedStoragePath, relative: &str) -> Result<Vec<(String, Result<ResolvedStoragePath>)>> {
        let mut children = Vec::new();
        if source.path().rank() == 0 {
            let mut entries = tokio::fs::read_dir(source.path().iter().next().unwrap_or_default())
                .await
                .map_err(LibraryMutation::io_error)?;
            while let Some(entry) = entries.next_entry().await.map_err(LibraryMutation::io_error)? {
                let path = entry.path();
                let name = entry
                    .file_name()
                    .to_str()
                    .map(str::to_string)
                    .ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_message("entry name is not UTF-8"))?;
                let relative = format!("{}/{name}", relative.trim_end_matches('/'));
                let result = async {
                    let meta = tokio::fs::symlink_metadata(&path).await.map_err(LibraryMutation::io_error)?;
                    if meta.is_symlink() || (!meta.is_dir() && !meta.is_file()) {
                        return Err(Error::new(ErrorKind::UnsupportedType).with_message("cannot traverse a symbolic link or special entry"));
                    }
                    Ok(source.at(path.to_str().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?)?)
                }
                .await;
                children.push((relative, result));
            }
        } else {
            let mut entries = source.find_entries(false, WorkClass::Foreground).await?;
            while let Some(entry) = entries.next().await {
                let entry = entry?;
                let name = entry.path.file_name().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
                let relative = format!("{}/{name}", relative.trim_end_matches('/'));
                let result = if matches!(entry.detail, FsEntryDetail::Link { .. }) {
                    Err(Error::new(ErrorKind::UnsupportedType).with_message("cannot traverse a symbolic link"))
                } else {
                    Ok(source.at(entry.path.iter().last().unwrap_or_default())?)
                };
                children.push((relative, result));
            }
        }
        children.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(children)
    }

    fn delete_tree<'a>(
        &'a self,
        library: &'a str,
        source: ResolvedStoragePath,
        relative: &'a str,
        record: &'a Arc<Mutex<OperationRecord>>,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
        Box::pin(async move {
            Self::check_cancel(Some(record))?;
            record.lock().changes.lock().include_entry(library, relative)?;
            self.mutation.destination(library, relative, false).await?;
            let entry = source.get_entry(WorkClass::Foreground).await?;
            if matches!(entry.detail, FsEntryDetail::Dir { .. }) {
                let mut failed = false;
                for (relative, child) in self.children(&source, relative).await? {
                    Self::check_cancel(Some(record))?;
                    let result = async { self.delete_tree(library, child?, &relative, record).await }.await;
                    if let Err(error) = result {
                        if *error.kind() == ErrorKind::Cancelled {
                            return Err(error);
                        }
                        failed = true;
                        Self::failure(record, &relative, error);
                    }
                }
                if failed {
                    return Ok(());
                }
                self.mutation.storage.remove_dir(source.path()).await?;
            } else {
                self.mutation.storage.remove_file(source.path()).await?;
            }
            Self::processed(Some(record));
            Ok(())
        })
    }

    fn create(&self, library: &str, kind: models::OperationKind) -> Arc<Mutex<OperationRecord>> {
        self.reap();
        let id = format!("op_{}", self.ids.lock().create());
        let record = Arc::new(Mutex::new(OperationRecord {
            model: models::Operation::new(id.clone(), kind, models::OperationStatus::Pending, library.to_string(), 0, 0, Vec::new(), Utc::now()),
            cancel: CancellationToken::new(),
            changes: Arc::new(Mutex::new(ListingInvalidation::default())),
            scan: None,
        }));
        self.operations.lock().insert(id, record.clone());
        record
    }

    fn record(&self, id: &str) -> Result<Arc<Mutex<OperationRecord>>> {
        self.operations
            .lock()
            .get(id)
            .cloned()
            .ok_or_else(|| Error::new(ErrorKind::NotFound).with_message("operation not found"))
    }

    fn check_cancel(record: Option<&Arc<Mutex<OperationRecord>>>) -> Result<()> {
        if record.is_some_and(|record| record.lock().cancel.is_cancelled()) {
            return Err(Error::new(ErrorKind::Cancelled));
        }
        Ok(())
    }

    /// Runs `work` until the Operation is cancelled. Only work that leaves nothing behind when it is dropped runs here.
    async fn unless_cancelled<T, E: Into<Error>>(record: Option<&Arc<Mutex<OperationRecord>>>, work: impl Future<Output = std::result::Result<T, E>>) -> Result<T> {
        let Some(record) = record else {
            return work.await.map_err(Into::into);
        };
        let cancel = record.lock().cancel.clone();
        tokio::select! { biased; result = work => result.map_err(Into::into), _ = cancel.cancelled() => Err(Error::new(ErrorKind::Cancelled)) }
    }

    fn processed(record: Option<&Arc<Mutex<OperationRecord>>>) {
        if let Some(record) = record {
            record.lock().model.processed_count += 1;
        }
    }
    fn skipped(record: Option<&Arc<Mutex<OperationRecord>>>) {
        if let Some(record) = record {
            record.lock().model.skipped_count += 1;
        }
    }

    fn failure(record: &Arc<Mutex<OperationRecord>>, path: &str, error: Error) {
        if *error.kind() == ErrorKind::Cancelled {
            return;
        }
        let api = ApiError::from(error);
        let mut failure = models::OperationFailure::new(path.to_string(), api.body.code);
        failure.message = api.body.detail;
        record.lock().model.failed_entries.push(failure);
    }

    /// Moves a pending operation to running, unless it was cancelled while it waited.
    /// `cancel` runs under the same lock, so a cancelled operation never goes back to running.
    fn begin(record: &Mutex<OperationRecord>) -> bool {
        let mut record = record.lock();
        if record.cancel.is_cancelled() {
            return false;
        }
        record.model.status = models::OperationStatus::Running;
        true
    }

    /// 一覧とタイムラインへ変更を反映してから、終わった状態にする。
    async fn finish(&self, record: &Arc<Mutex<OperationRecord>>) {
        let changes = record.lock().changes.lock().clone();
        self.mutation.apply_changes(&changes).await;
        let mut record = record.lock();
        record.model.status = if record.cancel.is_cancelled() {
            models::OperationStatus::Cancelled
        } else if record.model.failed_entries.is_empty() {
            models::OperationStatus::Succeeded
        } else {
            models::OperationStatus::Failed
        };
        record.model.finished_at = Some(Nullable::Present(Utc::now()));
    }

    fn reap(&self) {
        let before = Utc::now() - Duration::hours(1);
        self.operations.lock().retain(|_, record| match &record.lock().model.finished_at {
            Some(Nullable::Present(time)) => *time > before,
            _ => true,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omnius_pxna_engine::{
        model::Rating,
        test_hooks::{HeldPoint, TestPoint},
    };
    use testresult::TestResult;

    /// A copy or move of one source of the Library `test` to `destination`, which names `folderPath` or `path`.
    fn request(source: &str, folder: bool, mut destination: serde_json::Value, conflict: &str) -> Result<models::EntryTransferRequest> {
        destination["libraryId"] = "test".into();
        let view = if folder { "folder" } else { "file" };
        serde_json::from_value(serde_json::json!({
            "sources": [{"libraryId": "test", "path": source, "view": view}],
            "destination": destination,
            "conflict": conflict,
        }))
        .map_err(|error| Error::from_error(error, ErrorKind::InvalidInput))
    }

    async fn completed(state: &crate::state::DaemonState, id: &str) -> Result<models::Operation> {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let operation = state.operations.get(id)?;
                if !matches!(operation.status, models::OperationStatus::Pending | models::OperationStatus::Running) {
                    return Ok(operation);
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .map_err(|error| Error::from_error(error, ErrorKind::Timeout))?
    }

    #[tokio::test]
    async fn duplicate_in_same_folder_preserves_source_and_existing_candidates_test() -> TestResult {
        let (_dir, state) = crate::service::mutation::tests::state().await?;
        let root = &state.conf.libraries[0].path;
        std::fs::write(root.join("source.txt"), b"source")?;
        std::fs::write(root.join("source (1).txt"), b"existing")?;
        std::fs::create_dir(root.join("folder"))?;
        std::fs::create_dir(root.join("folder (1)"))?;
        std::fs::write(root.join("folder/nested.txt"), b"nested")?;
        std::fs::write(root.join("folder (1)/keep.txt"), b"keep")?;
        for (path, folder) in [("/source.txt", false), ("/folder", true)] {
            let request = request(path, folder, serde_json::json!({"folderPath":"/"}), "rename")?;
            let started = state.operations.copy(&request).await?;
            let operation = completed(&state, &started.id).await?;
            assert_eq!(operation.status, models::OperationStatus::Succeeded);
            assert!(operation.failed_entries.is_empty());
            let results = operation.result_entries.ok_or("missing result entries")?;
            assert_eq!(results.len(), 1);
            assert_ne!(results[0].path, path);
            let published = root.join(results[0].path.trim_start_matches('/'));
            assert_eq!(
                std::fs::read(if folder { published.join("nested.txt") } else { published })?,
                if folder { b"nested".as_slice() } else { b"source".as_slice() }
            );
        }
        assert_eq!(std::fs::read(root.join("source.txt"))?, b"source");
        assert_eq!(std::fs::read(root.join("source (1).txt"))?, b"existing");
        assert_eq!(std::fs::read(root.join("folder/nested.txt"))?, b"nested");
        assert_eq!(std::fs::read(root.join("folder (1)/keep.txt"))?, b"keep");
        Ok(())
    }

    #[tokio::test]
    async fn duplicate_does_not_allow_overwrite_move_or_descendants_test() -> TestResult {
        let (_dir, state) = crate::service::mutation::tests::state().await?;
        let root = &state.conf.libraries[0].path;
        std::fs::write(root.join("source.txt"), b"source")?;
        std::fs::create_dir(root.join("folder"))?;
        std::fs::create_dir(root.join("folder/child"))?;
        for folder in [false, true] {
            let source = if folder { "/folder" } else { "/source.txt" };
            for conflict in ["fail", "skip", "overwrite"] {
                let request = request(source, folder, serde_json::json!({"folderPath":"/"}), conflict)?;
                assert_eq!(state.operations.copy(&request).await.unwrap_err().kind(), &ErrorKind::InvalidInput);
            }
            let request = request(source, folder, serde_json::json!({"folderPath":"/"}), "rename")?;
            assert!(state.operations.move_entries(&request).await.is_err());
        }
        for destination in ["/folder", "/folder/child"] {
            let request = request("/folder", true, serde_json::json!({"folderPath":destination}), "rename")?;
            assert_eq!(state.operations.copy(&request).await.unwrap_err().kind(), &ErrorKind::InvalidInput);
        }
        assert_eq!(std::fs::read(root.join("source.txt"))?, b"source");
        Ok(())
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn duplicate_rejects_alias_parent_inside_source_test() -> TestResult {
        let (_dir, state) = crate::service::mutation::tests::state().await?;
        let root = &state.conf.libraries[0].path;
        std::fs::create_dir(root.join("folder"))?;
        std::os::unix::fs::symlink(root.join("folder"), root.join("folder/alias"))?;
        let request = request("/folder", true, serde_json::json!({"path":"/folder/alias"}), "rename")?;
        assert_eq!(state.operations.copy(&request).await.unwrap_err().kind(), &ErrorKind::InvalidInput);
        assert!(!root.join("folder/alias (1)").exists());
        Ok(())
    }

    #[tokio::test]
    async fn running_cancel_keeps_completed_entries_and_discards_partial_file_test() -> TestResult {
        let (_dir, state) = crate::service::mutation::tests::state().await?;
        let root = &state.conf.libraries[0].path;
        std::fs::create_dir(root.join("source"))?;
        std::fs::write(root.join("source/000-done.txt"), b"done")?;
        std::fs::File::create(root.join("source/999-large.bin"))?.set_len(128 * 1024 * 1024)?;
        let request = request("/source", true, serde_json::json!({"path":"/destination"}), "fail")?;
        let operation = state.operations.copy(&request).await?;
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while state.operations.get(&operation.id)?.processed_count < 2 {
                tokio::task::yield_now().await;
            }
            Ok::<_, Error>(())
        })
        .await??;
        state.operations.cancel(&operation.id)?;
        let completed = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let operation = state.operations.get(&operation.id)?;
                if operation.status == models::OperationStatus::Cancelled {
                    return Ok::<_, Error>(operation);
                }
                tokio::task::yield_now().await;
            }
        })
        .await??;
        assert_eq!(completed.processed_count, 2);
        assert_eq!(std::fs::read(root.join("destination/000-done.txt"))?, b"done");
        assert!(!root.join("destination/999-large.bin").exists());
        assert!(root.join("source/999-large.bin").exists());
        // The staging file of the partial copy is removed before the Operation ends.
        assert_eq!(names(&root.join("destination"))?, ["000-done.txt"]);
        Ok(())
    }

    #[tokio::test]
    async fn a_cancel_while_a_file_is_published_waits_for_the_publication_test() -> TestResult {
        let (_dir, state) = crate::service::mutation::tests::state().await?;
        let root = &state.conf.libraries[0].path;
        std::fs::create_dir(root.join("source"))?;
        std::fs::write(root.join("source/a.txt"), b"a")?;
        std::fs::write(root.join("source/b.txt"), b"b")?;
        let held = HeldPoint::hold(TestPoint::Published);
        let request = request("/source", true, serde_json::json!({"path":"/destination"}), "fail")?;
        let operation = state.operations.copy(&request).await?;
        held.reached().await;
        state.operations.cancel(&operation.id)?;
        // Let the Operation see the cancel while the publication is still held.
        tokio::task::yield_now().await;
        held.release();
        let completed = completed(&state, &operation.id).await?;
        assert_eq!(completed.status, models::OperationStatus::Cancelled);
        // The folder and the file that was being published are processed, and the next file is not started.
        assert_eq!(completed.processed_count, 2);
        assert_eq!(names(&root.join("destination"))?, ["a.txt"]);
        assert_eq!(std::fs::read(root.join("destination/a.txt"))?, b"a");
        Ok(())
    }

    #[tokio::test]
    async fn a_move_whose_request_is_dropped_while_publishing_carries_the_rating_test() -> TestResult {
        let (_dir, state) = crate::service::mutation::tests::state().await?;
        let root = &state.conf.libraries[0].path;
        std::fs::write(root.join("source.txt"), b"source")?;
        state.rating_tags.set_rating("owner", "test", "/source.txt", Some(Rating::Good)).await?;
        let held = HeldPoint::hold(TestPoint::Published);
        let request = request("/source.txt", false, serde_json::json!({"path":"/moved.txt"}), "fail")?;
        let operations = state.operations.clone();
        let response = tokio::spawn(async move { operations.move_entries(&request).await });
        held.reached().await;
        // The client disconnects while the file is being renamed, which drops the request.
        response.abort();
        held.release();
        let operation = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let finished = state.operations.list().into_iter().find(|operation| operation.finished_at.is_some());
                if let Some(operation) = finished {
                    return operation;
                }
                tokio::task::yield_now().await;
            }
        })
        .await?;
        assert_eq!(operation.status, models::OperationStatus::Succeeded);
        assert_eq!(operation.processed_count, 1);
        assert_eq!(std::fs::read(root.join("moved.txt"))?, b"source");
        assert_eq!(state.rating_tags.rating("owner", "test", "/moved.txt").await?, Some(Rating::Good));
        assert_eq!(state.rating_tags.rating("owner", "test", "/source.txt").await?, None);
        Ok(())
    }

    #[tokio::test]
    async fn a_delete_whose_request_is_dropped_after_the_removal_forgets_the_rating_test() -> TestResult {
        let (_dir, state) = crate::service::mutation::tests::state().await?;
        let root = &state.conf.libraries[0].path;
        std::fs::write(root.join("source.txt"), b"source")?;
        state.rating_tags.set_rating("owner", "test", "/source.txt", Some(Rating::Good)).await?;
        let held = HeldPoint::hold(TestPoint::Removed);
        let request: models::EntryDeleteRequest = serde_json::from_value(serde_json::json!({"targets": [{"libraryId": "test", "path": "/source.txt", "view": "file"}]}))?;
        let operations = state.operations.clone();
        let response = tokio::spawn(async move { operations.delete_entries(&request).await });
        held.reached().await;
        // The client disconnects right after the file is removed, which drops the request.
        response.abort();
        held.release();
        let operation = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let finished = state.operations.list().into_iter().find(|operation| operation.finished_at.is_some());
                if let Some(operation) = finished {
                    return operation;
                }
                tokio::task::yield_now().await;
            }
        })
        .await?;
        assert_eq!(operation.status, models::OperationStatus::Succeeded);
        assert_eq!(operation.processed_count, 1);
        assert!(!root.join("source.txt").exists());
        assert_eq!(state.rating_tags.rating("owner", "test", "/source.txt").await?, None);
        Ok(())
    }

    /// The names in `dir`, sorted.
    fn names(dir: &Path) -> Result<Vec<String>> {
        let mut names = std::fs::read_dir(dir)
            .map_err(LibraryMutation::io_error)?
            .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(LibraryMutation::io_error)?;
        names.sort();
        Ok(names)
    }

    /// Waits until the task of the operation has ended, which drops its share of the record.
    /// What is left is the share in the operation list and the one the caller holds.
    async fn wait_for_task(record: &Arc<Mutex<OperationRecord>>) -> TestResult {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while Arc::strong_count(record) > 2 {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        Ok(())
    }

    /// Cancels a pending operation in the same step that frees its permit, and checks that no later state but `Cancelled` is seen.
    async fn cancel_as_the_permit_is_freed(state: &crate::state::DaemonState, start: impl AsyncFn() -> Result<models::Operation>) -> TestResult {
        let permits = state.operations.permits.clone().acquire_many_owned(4).await?;
        let operation = start().await?;
        assert_eq!(operation.status, models::OperationStatus::Pending);
        let record = state.operations.record(&operation.id)?;
        // Let the task reach its wait for a permit.
        tokio::task::yield_now().await;
        assert_eq!(state.operations.cancel(&operation.id)?.status, models::OperationStatus::Cancelled);
        drop(permits);
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while Arc::strong_count(&record) > 2 {
                assert_eq!(state.operations.get(&operation.id)?.status, models::OperationStatus::Cancelled);
                tokio::task::yield_now().await;
            }
            Ok::<_, Error>(())
        })
        .await??;
        assert_eq!(state.operations.get(&operation.id)?.status, models::OperationStatus::Cancelled);
        Ok(())
    }

    // Moving one Entry within its Library and deleting one file run in the request, and a cancel can come in on another thread
    // between listing the Operation and starting it. That cannot be timed from a test, so `begin` is checked on its own.
    #[tokio::test]
    async fn a_cancelled_operation_does_not_begin_test() -> TestResult {
        let (_dir, state) = crate::service::mutation::tests::state().await?;
        let record = state.operations.create("test", models::OperationKind::Delete);
        let id = record.lock().model.id.clone();
        assert_eq!(state.operations.cancel(&id)?.status, models::OperationStatus::Cancelled);
        assert!(!OperationService::begin(&record));
        assert_eq!(state.operations.get(&id)?.status, models::OperationStatus::Cancelled);

        let record = state.operations.create("test", models::OperationKind::Move);
        assert!(OperationService::begin(&record));
        assert_eq!(record.lock().model.status, models::OperationStatus::Running);
        Ok(())
    }

    // Whether the task sees the permit or the cancellation first is random, so each operation is tried several times.
    #[tokio::test]
    async fn a_cancelled_copy_does_not_run_when_its_permit_is_freed_test() -> TestResult {
        let (_dir, state) = crate::service::mutation::tests::state().await?;
        let root = &state.conf.libraries[0].path;
        std::fs::write(root.join("source.txt"), b"source")?;
        let request = request("/source.txt", false, serde_json::json!({"path":"/destination.txt"}), "fail")?;
        for _ in 0..16 {
            cancel_as_the_permit_is_freed(&state, async || state.operations.copy(&request).await).await?;
        }
        assert!(!root.join("destination.txt").exists());
        Ok(())
    }

    #[tokio::test]
    async fn a_cancelled_delete_does_not_run_when_its_permit_is_freed_test() -> TestResult {
        let (_dir, state) = crate::service::mutation::tests::state().await?;
        let root = &state.conf.libraries[0].path;
        std::fs::create_dir(root.join("source"))?;
        std::fs::write(root.join("source/file.txt"), b"source")?;
        let request: models::EntryDeleteRequest =
            serde_json::from_value(serde_json::json!({"targets": [{"libraryId": "test", "path": "/source", "view": "folder"}], "recursive": true}))?;
        for _ in 0..16 {
            cancel_as_the_permit_is_freed(&state, async || state.operations.delete_entries(&request).await).await?;
        }
        assert!(root.join("source/file.txt").exists());
        Ok(())
    }

    #[tokio::test]
    async fn pending_cancel_preserves_source_and_completed_retention_test() -> TestResult {
        let (_dir, state) = crate::service::mutation::tests::state().await?;
        let source = state.conf.libraries[0].path.join("source.txt");
        std::fs::write(&source, b"source")?;
        let permits = state.operations.permits.clone().acquire_many_owned(4).await?;
        let request = request("/source.txt", false, serde_json::json!({"path":"/destination.txt"}), "fail")?;
        let operation = state.operations.copy(&request).await?;
        assert_eq!(operation.status, models::OperationStatus::Pending);
        let cancelled = state.operations.cancel(&operation.id)?;
        assert_eq!(cancelled.status, models::OperationStatus::Cancelled);
        drop(permits);
        // The task writes the final state as it ends, so wait for it before the state is changed below.
        wait_for_task(&state.operations.record(&operation.id)?).await?;
        assert!(source.exists());
        assert!(!state.conf.libraries[0].path.join("destination.txt").exists());
        assert_eq!(state.operations.cancel(&operation.id)?.status, models::OperationStatus::Cancelled);
        state.operations.record(&operation.id)?.lock().model.finished_at = Some(Nullable::Present(Utc::now() - Duration::hours(2)));
        assert_eq!(state.operations.get(&operation.id).unwrap_err().kind(), &ErrorKind::NotFound);
        Ok(())
    }
}
