//! The walk of a tree for copy, move and delete: how a request is checked, which commits it makes through the scope, and what it reports as it goes.
//!
//! A caller needs no Operation record. It passes a [`WalkControl`] to stop the walk and to hear of its progress, and the walk returns what it did
//! ([Library Mutation Design §2](../../../../../../docs/design/library-mutation.md#2-responsibilities-and-boundaries)).
use std::{
    collections::HashSet,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
};

use futures::StreamExt as _;
use tokio_util::sync::CancellationToken;

use crate::{
    core::{
        nfs::{ConflictPolicy, Publish},
        work::WorkClass,
    },
    model::{Entry, EntryView, FsEntryDetail},
    prelude::*,
    service::{
        library::{
            LibraryRelativePath,
            mutation::{LibraryMutation, LibraryMutationService, scope::folders::NewFolder},
        },
        storage::ResolvedStoragePath,
    },
};

/// An Entry named by its Library, its path and the face it is named with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryRef {
    pub library_id: String,
    pub path: String,
    pub view: Option<EntryView>,
}

/// Where a transfer goes: the exact `path` of one source, or the `folder_path` that receives every source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferDestination {
    pub library_id: String,
    pub path: Option<String>,
    pub folder_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferRequest {
    pub sources: Vec<EntryRef>,
    pub destination: TransferDestination,
    pub conflict: ConflictPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteRequest {
    pub targets: Vec<EntryRef>,
    pub recursive: bool,
}

/// Hears of a walk as it goes, so that a caller can show progress while the walk runs.
pub trait WalkListener: Send + Sync {
    fn processed(&self) {}
    fn skipped(&self) {}
    fn failed(&self, _path: &str, _error: &Arc<Error>) {}
    fn entry(&self, _entry: &Entry) {}
}

/// How a caller stops a walk, and who hears of it.
#[derive(Clone)]
pub struct WalkControl {
    cancel: CancellationToken,
    listener: Option<Arc<dyn WalkListener>>,
}

impl WalkControl {
    pub fn new(cancel: CancellationToken) -> Self {
        Self { cancel, listener: None }
    }

    pub fn with_listener(mut self, listener: Arc<dyn WalkListener>) -> Self {
        self.listener = Some(listener);
        self
    }

    pub fn cancel(&self) -> &CancellationToken {
        &self.cancel
    }
}

/// An Entry that a walk did not process, and why.
#[derive(Debug, Clone)]
pub struct WalkFailure {
    pub path: String,
    pub error: Arc<Error>,
}

/// What a walk did: the Entries it made, how many it processed or skipped, and what failed. A cancelled walk keeps what it had done.
#[derive(Debug, Default, Clone)]
pub struct WalkOutcome {
    pub entries: Vec<Entry>,
    pub processed: u64,
    pub skipped: u64,
    pub failures: Vec<WalkFailure>,
    pub cancelled: bool,
}

/// The state of one walk: the totals it keeps, and the control that stops it.
pub(crate) struct WalkReport {
    control: WalkControl,
    outcome: Mutex<WalkOutcome>,
}

impl WalkReport {
    fn new(control: WalkControl) -> Self {
        Self {
            control,
            outcome: Mutex::new(WalkOutcome::default()),
        }
    }

    fn check_cancelled(&self) -> Result<()> {
        if self.control.cancel.is_cancelled() {
            return Err(Error::new(ErrorKind::Cancelled));
        }
        Ok(())
    }

    fn processed(&self) {
        self.outcome.lock().processed += 1;
        if let Some(listener) = &self.control.listener {
            listener.processed();
        }
    }

    fn skipped(&self) {
        self.outcome.lock().skipped += 1;
        if let Some(listener) = &self.control.listener {
            listener.skipped();
        }
    }

    fn entries(&self, entries: Vec<Entry>) {
        for entry in &entries {
            if let Some(listener) = &self.control.listener {
                listener.entry(entry);
            }
        }
        self.outcome.lock().entries.extend(entries);
    }

    /// A cancellation is not a failure of an Entry.
    fn failure(&self, path: &str, error: Error) {
        if *error.kind() == ErrorKind::Cancelled {
            return;
        }
        warn!(?error, path, "an entry of a walk failed");
        let error = Arc::new(error);
        if let Some(listener) = &self.control.listener {
            listener.failed(path, &error);
        }
        self.outcome.lock().failures.push(WalkFailure { path: path.to_string(), error });
    }

    fn finish(self) -> WalkOutcome {
        let mut outcome = self.outcome.into_inner();
        outcome.cancelled = self.control.cancel.is_cancelled();
        outcome
    }
}

struct Transfer {
    src_library: String,
    dst_library: String,
    pairs: Vec<TransferPair>,
    moving: bool,
    conflict: ConflictPolicy,
    swept: Mutex<HashSet<PathBuf>>,
}

/// One source and where it goes. `folder` is the face the source was named with.
struct TransferPair {
    src: String,
    dst: String,
    folder: bool,
}

/// A transfer whose request has been checked, ready to walk.
pub struct PreparedTransfer(Transfer);

impl PreparedTransfer {
    /// The Library the sources are in and the Library that receives them.
    pub fn libraries(&self) -> (&str, &str) {
        (&self.0.src_library, &self.0.dst_library)
    }

    pub fn is_move(&self) -> bool {
        self.0.moving
    }

    /// One source that moves within its Library is a rename, which can finish before the caller answers.
    pub fn is_single_rename(&self) -> bool {
        self.0.moving && self.0.pairs.len() == 1 && self.0.src_library == self.0.dst_library
    }
}

/// A deletion whose request has been checked, ready to walk.
pub struct PreparedDelete {
    library: String,
    targets: Vec<(String, bool)>,
    recursive: bool,
}

impl PreparedDelete {
    pub fn library(&self) -> &str {
        &self.library
    }

    /// One file, or folders without `recursive`, can be deleted before the caller answers.
    pub fn is_small(&self) -> bool {
        let files = self.targets.iter().filter(|(_, folder)| !folder).count();
        let trees = self.recursive && self.targets.iter().any(|(_, folder)| *folder);
        files <= 1 && !trees
    }
}

/// Walks trees for transfers and deletions through the scope of the Library mutation service.
#[derive(Clone)]
pub struct TreeWalker {
    mutation: LibraryMutationService,
}

impl TreeWalker {
    pub fn new(mutation: LibraryMutationService) -> Self {
        Self { mutation }
    }

    /// Whether an Entry named with `view` is a folder: a folder or an archive's root. Any other view is the file.
    fn is_folder(view: Option<EntryView>) -> bool {
        view == Some(EntryView::Folder)
    }

    /// The one Library of the given Entries. Sources in several Libraries are not accepted.
    fn one_library(refs: &[EntryRef]) -> Result<&str> {
        let first = refs.first().ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_message("name at least one Entry"))?;
        if refs.iter().any(|entry| entry.library_id != first.library_id) {
            return Err(Error::new(ErrorKind::InvalidInput).with_message("the Entries must be in one Library"));
        }
        Ok(&first.library_id)
    }

    /// Checks a copy or a move before anything changes.
    pub async fn prepare_transfer(&self, request: &TransferRequest, moving: bool) -> Result<PreparedTransfer> {
        Ok(PreparedTransfer(self.prepare(request, moving).await?))
    }

    /// Checks a deletion before anything changes: the Entries, and that a folder that is not empty comes with `recursive`.
    pub async fn prepare_delete(&self, request: &DeleteRequest) -> Result<PreparedDelete> {
        let library = Self::one_library(&request.targets)?.to_string();
        let recursive = request.recursive;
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
        Ok(PreparedDelete { library, targets, recursive })
    }

    /// Walks a transfer to its end, or to the point where `control` stops it. Whatever it committed stays committed and is recorded once.
    pub async fn transfer(&self, walk: &PreparedTransfer, control: WalkControl) -> WalkOutcome {
        let transfer = &walk.0;
        let report = WalkReport::new(control.clone());
        let cancel = control.cancel.clone();
        let (this, progress) = (self, &report);
        let single = walk.is_single_rename();
        let outcome = self
            .mutation
            .execute(&cancel, async |scope| {
                if single {
                    let pair = &transfer.pairs[0];
                    match this.rename(scope, transfer, pair, progress).await {
                        Ok(entries) => progress.entries(entries),
                        Err(error) => progress.failure(&pair.src, error),
                    }
                    return Ok(());
                }
                for pair in &transfer.pairs {
                    if progress.check_cancelled().is_err() {
                        break;
                    }
                    let result = async {
                        let source = this.mutation.source(&transfer.src_library, &pair.src, pair.folder, transfer.moving).await?;
                        let dst = this.mutation.destination(&transfer.dst_library, &pair.dst).await?;
                        this.transfer_entry(scope, transfer, source, pair.src.clone(), LibraryMutationService::local(&dst)?.to_path_buf(), progress)
                            .await
                    }
                    .await;
                    match result {
                        Ok(entries) => progress.entries(entries),
                        Err(error) => progress.failure(&pair.src, error),
                    }
                }
                Ok(())
            })
            .await;
        // The scope could not be opened, or what it committed could not be applied everywhere.
        if let Err(error) = outcome {
            report.failure(&transfer.pairs[0].src, error);
        }
        report.finish()
    }

    /// Walks a deletion to its end, or to the point where `control` stops it.
    pub async fn delete(&self, walk: &PreparedDelete, control: WalkControl) -> WalkOutcome {
        let report = WalkReport::new(control.clone());
        let cancel = control.cancel.clone();
        let (this, progress, library, targets, recursive) = (self, &report, &walk.library, &walk.targets, walk.recursive);
        let small = walk.is_small();
        let outcome = self
            .mutation
            .execute(&cancel, async |scope| {
                for (path, folder) in targets {
                    if !small && progress.check_cancelled().is_err() {
                        break;
                    }
                    if small {
                        match this.delete_target(scope, library, path, *folder).await {
                            Ok(()) => progress.processed(),
                            Err(error) => progress.failure(path, error),
                        }
                        continue;
                    }
                    let result = async {
                        if *folder && !recursive {
                            this.delete_target(scope, library, path, true).await?;
                            progress.processed();
                            return Ok(());
                        }
                        let source = this.mutation.source(library, path, *folder, true).await?;
                        this.delete_tree(scope, library, source, path, progress).await
                    }
                    .await;
                    if let Err(error) = result {
                        progress.failure(path, error);
                    }
                }
                Ok(())
            })
            .await;
        if let Err(error) = outcome {
            report.failure(&walk.targets[0].0, error);
        }
        report.finish()
    }

    /// A metadata-only rename of one source within its Library. An `overwrite` onto a folder of the same name merges into it by renaming each child.
    async fn rename(&self, scope: &LibraryMutation, transfer: &Transfer, pair: &TransferPair, progress: &WalkReport) -> Result<Vec<Entry>> {
        let library = &transfer.src_library;
        let source = self.mutation.source(library, &pair.src, pair.folder, true).await?;
        let destination = self.mutation.destination(library, &pair.dst).await?;
        let merge = pair.folder
            && transfer.conflict == ConflictPolicy::Overwrite
            && tokio::fs::symlink_metadata(LibraryMutationService::local(&destination)?)
                .await
                .is_ok_and(|meta| meta.is_dir());
        if merge {
            let mut result = self
                .transfer_entry(
                    scope,
                    transfer,
                    source,
                    pair.src.clone(),
                    LibraryMutationService::local(&destination)?.to_path_buf(),
                    progress,
                )
                .await?;
            result.truncate(1);
            return Ok(result);
        }
        match scope
            .rename(
                library,
                LibraryMutationService::local(source.path())?,
                library,
                LibraryMutationService::local(&destination)?,
                transfer.conflict,
                pair.folder,
            )
            .await?
        {
            Publish::Published { dst, .. } => {
                progress.processed();
                Ok(vec![self.mutation.entry(library, &LibraryMutationService::nested(Path::new(&dst))?).await?])
            }
            Publish::Skipped => {
                progress.skipped();
                Ok(Vec::new())
            }
        }
    }

    /// Deletes one file, or one folder with nothing in it.
    async fn delete_target(&self, scope: &LibraryMutation, library: &str, path: &str, folder: bool) -> Result<()> {
        let source = self.mutation.source(library, path, folder, true).await?;
        let local = LibraryMutationService::local(source.path())?;
        if folder {
            scope.remove_dir(library, local).await
        } else {
            scope.remove_file(library, local).await
        }
    }

    async fn prepare(&self, request: &TransferRequest, moving: bool) -> Result<Transfer> {
        let library = Self::one_library(&request.sources)?;
        self.mutation.library(library, moving)?;
        let destination = &request.destination;
        let dst_library = destination.library_id.as_str();
        self.mutation.library(dst_library, true)?;
        let conflict = request.conflict;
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
            let dst = self.mutation.destination(dst_library, &dst).await?;
            let dst_path = self.mutation.relative(dst_library, &dst)?;
            let source = self.mutation.source(library, &src_path, folder, moving).await?;
            if source.path().rank() == 0 {
                let source_path = Path::new(source.path().iter().next().unwrap_or_default());
                let source_canonical = tokio::fs::canonicalize(source_path).await.map_err(LibraryMutationService::io_error)?;
                let dst_local = LibraryMutationService::local(&dst)?;
                let dst_canonical = match tokio::fs::canonicalize(dst_local).await {
                    Ok(path) => path,
                    Err(_) => tokio::fs::canonicalize(dst_local.parent().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?)
                        .await
                        .map_err(LibraryMutationService::io_error)?
                        .join(dst_local.file_name().unwrap_or_default()),
                };
                let same = dst_canonical == source_canonical;
                let duplicate = same && !moving && conflict == ConflictPolicy::Rename;
                // 別名候補は宛先の親に作る。ソース配下の symlink 経由でも自己配下へ作らない。
                let parent_inside_source = folder
                    && tokio::fs::canonicalize(dst_local.parent().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?)
                        .await
                        .map_err(LibraryMutationService::io_error)?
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
        Ok(Transfer {
            src_library: library.to_string(),
            dst_library: dst_library.to_string(),
            pairs,
            moving,
            conflict,
            swept: Mutex::new(HashSet::new()),
        })
    }

    fn transfer_entry<'a>(
        &'a self,
        scope: &'a LibraryMutation,
        transfer: &'a Transfer,
        source: ResolvedStoragePath,
        relative: String,
        destination: PathBuf,
        progress: &'a WalkReport,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Entry>>> + Send + 'a>> {
        Box::pin(async move {
            progress.check_cancelled()?;
            // 実行中に親が差し替わっても、各エントリを置く前に再度境界を検査する。
            let dst_relative = self.mutation.relative(&transfer.dst_library, &LibraryMutationService::nested(&destination)?)?;
            self.mutation.destination(&transfer.dst_library, &dst_relative).await?;
            let entry = source.get_entry(WorkClass::Foreground).await?;
            if matches!(entry.detail, FsEntryDetail::Dir { .. }) {
                // A file in the way of a folder is replaced. A symbolic link is not.
                if transfer.conflict == ConflictPolicy::Overwrite && tokio::fs::symlink_metadata(&destination).await.is_ok_and(|meta| !meta.is_dir()) {
                    scope.remove_tree(&transfer.dst_library, &destination).await?;
                }
                let (destination, merged) = match scope.new_folder(&transfer.dst_library, &destination, transfer.conflict).await? {
                    NewFolder::Skipped => {
                        progress.skipped();
                        return Ok(Vec::new());
                    }
                    NewFolder::Merged(destination) => (destination, true),
                    NewFolder::Created(destination) => (destination, false),
                };
                let results = vec![self.mutation.entry(&transfer.dst_library, &LibraryMutationService::nested(&destination)?).await?];
                progress.processed();
                for (child_relative, child) in self.children(&source, &relative).await? {
                    progress.check_cancelled()?;
                    let result = async {
                        let child = child?;
                        let name = child.path().file_name().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
                        self.transfer_entry(scope, transfer, child.clone(), child_relative.clone(), destination.join(name), progress)
                            .await
                    }
                    .await;
                    match result {
                        Ok(_) => {}
                        Err(error) if *error.kind() == ErrorKind::Cancelled => return Err(error),
                        Err(error) => progress.failure(&child_relative, error),
                    }
                }
                if transfer.moving {
                    // skip や個別失敗で残ったソースは保持する。
                    let mut remaining = source.find_entries(false, WorkClass::Foreground).await?;
                    if remaining.next().await.is_none() {
                        scope
                            .leave_folder(
                                &transfer.src_library,
                                LibraryMutationService::local(source.path())?,
                                &transfer.dst_library,
                                &destination,
                                merged,
                            )
                            .await?;
                    }
                }
                Ok(results)
            } else if matches!(entry.detail, FsEntryDetail::File { .. }) {
                // A folder in the way of a file is replaced entry by entry, and the file is published only if nothing took its place meanwhile.
                let mut conflict = transfer.conflict;
                if conflict == ConflictPolicy::Overwrite && tokio::fs::symlink_metadata(&destination).await.is_ok_and(|meta| meta.is_dir()) {
                    scope.remove_tree(&transfer.dst_library, &destination).await?;
                    conflict = ConflictPolicy::Fail;
                }
                let parent = destination.parent().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
                let sweep = transfer.swept.lock().insert(parent.to_path_buf());
                if sweep {
                    self.mutation.sweep_staging(&LibraryMutationService::nested(parent)?).await?;
                }
                progress.check_cancelled()?;
                let published = if transfer.moving && transfer.src_library == transfer.dst_library {
                    scope
                        .rename(
                            &transfer.src_library,
                            LibraryMutationService::local(source.path())?,
                            &transfer.dst_library,
                            &destination,
                            conflict,
                            false,
                        )
                        .await?
                } else if transfer.moving {
                    scope
                        .move_file(
                            &transfer.src_library,
                            LibraryMutationService::local(source.path())?,
                            &transfer.dst_library,
                            &destination,
                            conflict,
                        )
                        .await?
                } else {
                    scope.copy_file(source.path(), &transfer.dst_library, &destination, conflict).await?
                };
                match published {
                    Publish::Published { dst, .. } => {
                        progress.processed();
                        Ok(vec![self.mutation.entry(&transfer.dst_library, &LibraryMutationService::nested(Path::new(&dst))?).await?])
                    }
                    Publish::Skipped => {
                        progress.skipped();
                        Ok(Vec::new())
                    }
                }
            } else {
                Err(Error::new(ErrorKind::UnsupportedType).with_message("symbolic links cannot be traversed"))
            }
        })
    }

    async fn children(&self, source: &ResolvedStoragePath, relative: &str) -> Result<Vec<(String, Result<ResolvedStoragePath>)>> {
        let mut children = Vec::new();
        if source.path().rank() == 0 {
            let mut entries = tokio::fs::read_dir(source.path().iter().next().unwrap_or_default())
                .await
                .map_err(LibraryMutationService::io_error)?;
            while let Some(entry) = entries.next_entry().await.map_err(LibraryMutationService::io_error)? {
                let path = entry.path();
                let name = entry
                    .file_name()
                    .to_str()
                    .map(str::to_string)
                    .ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_message("entry name is not UTF-8"))?;
                let relative = format!("{}/{name}", relative.trim_end_matches('/'));
                let result = async {
                    let meta = tokio::fs::symlink_metadata(&path).await.map_err(LibraryMutationService::io_error)?;
                    if meta.is_symlink() || (!meta.is_dir() && !meta.is_file()) {
                        return Err(Error::new(ErrorKind::UnsupportedType).with_message("cannot traverse a symbolic link or special entry"));
                    }
                    source.at(path.to_str().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?)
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
        scope: &'a LibraryMutation,
        library: &'a str,
        source: ResolvedStoragePath,
        relative: &'a str,
        progress: &'a WalkReport,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
        Box::pin(async move {
            progress.check_cancelled()?;
            self.mutation.destination(library, relative).await?;
            let entry = source.get_entry(WorkClass::Foreground).await?;
            if matches!(entry.detail, FsEntryDetail::Dir { .. }) {
                let mut failed = false;
                for (relative, child) in self.children(&source, relative).await? {
                    progress.check_cancelled()?;
                    let result = async { self.delete_tree(scope, library, child?, &relative, progress).await }.await;
                    if let Err(error) = result {
                        if *error.kind() == ErrorKind::Cancelled {
                            return Err(error);
                        }
                        failed = true;
                        progress.failure(&relative, error);
                    }
                }
                if failed {
                    return Ok(());
                }
                scope.remove_dir(library, LibraryMutationService::local(source.path())?).await?;
            } else {
                scope.remove_file(library, LibraryMutationService::local(source.path())?).await?;
            }
            progress.processed();
            Ok(())
        })
    }
}
