use super::scope::{Destination, LibraryMutation, Source};
use omnius_pxna_engine::service::WorkClass;
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
};

use futures::StreamExt as _;
use jiff::{SignedDuration, Timestamp};
use omnius_core_base::tsid::TsidProvider;
use omnius_pxna_engine::{model::FsEntryDetail, service::ConflictPolicy};
use omnius_pxna_interface::{models, types::Nullable};
use tokio_util::sync::CancellationToken;

use crate::{
    error::ApiError,
    prelude::*,
    service::{library::LibraryRelativePath, mutation::LibraryMutationService, timeline::ScanHandle},
};

struct OperationRecord {
    model: models::Operation,
    cancel: CancellationToken,
    /// The progress of the timeline scan that a `timelineScan` follows, which identifies the scan.
    scan: Option<Arc<std::sync::atomic::AtomicU64>>,
}

enum Work {
    Transfer(Transfer),
    Delete { targets: Vec<(String, Source)>, recursive: bool },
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
    source: Source,
    dst: Destination,
    folder: bool,
}

/// ツリーを単件操作へ分解し、部分結果と協調キャンセルを所有する。
pub struct OperationService {
    mutation: Arc<LibraryMutationService>,
    ids: Arc<Mutex<dyn TsidProvider + Send + Sync>>,
    operations: Mutex<HashMap<String, Arc<Mutex<OperationRecord>>>>,
    permits: Arc<tokio::sync::Semaphore>,
}

impl OperationService {
    pub fn new(mutation: Arc<LibraryMutationService>, ids: Arc<Mutex<dyn TsidProvider + Send + Sync>>) -> Arc<Self> {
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
                record.model.finished_at = Some(Nullable::Present(Timestamp::now()));
            }
        }
        Ok(record.model.clone())
    }

    pub async fn copy(self: &Arc<Self>, request: &models::EntryTransferRequest) -> Result<models::Operation> {
        let transfer = self.prepare(request, false).await?;
        self.run(self.transfer_record(&transfer), Work::Transfer(transfer), true).await
    }

    pub async fn move_entries(self: &Arc<Self>, request: &models::EntryTransferRequest) -> Result<models::Operation> {
        let transfer = self.prepare(request, true).await?;
        let background = transfer.pairs.len() != 1 || transfer.src_library != transfer.dst_library;
        self.run(self.transfer_record(&transfer), Work::Transfer(transfer), background).await
    }

    pub async fn delete_entries(self: &Arc<Self>, request: &models::EntryDeleteRequest) -> Result<models::Operation> {
        let library = Self::one_library(&request.targets)?.to_string();
        let recursive = request.recursive.unwrap_or(false);
        self.mutation.library(&library, true)?;
        let mut targets = Vec::new();
        let mut files = 0;
        for target in &request.targets {
            let folder = Self::is_folder(target.view);
            let source = self.mutation.select(&library, &target.path, folder, true).await?;
            if folder && !recursive && source.resolved.find_entries(false, WorkClass::Foreground).await?.next().await.is_some() {
                return Err(Error::new(ErrorKind::InvalidInput).with_message("folder is not empty; recursive=true is required"));
            }
            if !folder {
                files += 1;
            }
            targets.push((target.path.clone(), source));
        }
        let background = files > 1 || (recursive && files < targets.len());
        let record = self.create(&library, models::OperationKind::Delete);
        self.run(record, Work::Delete { targets, recursive }, background).await
    }

    /// One task owns the terminal status, even when a synchronous caller disconnects.
    async fn run(self: &Arc<Self>, record: Arc<Mutex<OperationRecord>>, work: Work, background: bool) -> Result<models::Operation> {
        let initial = record.lock().model.clone();
        let cancel = record.lock().cancel.clone();
        let disconnect = (!background).then(|| cancel.clone().drop_guard());
        let service = self.clone();
        let task = tokio::spawn(async move {
            let _permit = if background {
                tokio::select! {
                    permit = service.permits.clone().acquire_owned() => permit.ok(),
                    _ = cancel.cancelled() => None,
                }
            } else {
                None
            };
            if Self::begin(&record) {
                let operation = record.clone();
                let mutation = service.mutation.clone();
                let result = mutation
                    .execute(cancel, move |scope| {
                        Box::pin(async move {
                            match work {
                                Work::Transfer(transfer) => {
                                    for pair in &transfer.pairs {
                                        Self::check_cancel(&operation)?;
                                        match service.transfer_entry(scope, &transfer, pair, &operation).await {
                                            Ok(Some(entry)) => operation.lock().model.result_entries.get_or_insert_with(Vec::new).push(entry),
                                            Ok(None) => {}
                                            Err(error) => Self::failure(&operation, &pair.src, error),
                                        }
                                    }
                                }
                                Work::Delete { targets, recursive } => {
                                    for (relative, source) in targets {
                                        Self::check_cancel(&operation)?;
                                        let result = if recursive {
                                            service.delete_tree(scope, &source, &relative, &operation).await
                                        } else {
                                            scope.remove(&source).await.map(|()| Self::processed(&operation))
                                        };
                                        if let Err(error) = result {
                                            Self::failure(&operation, &relative, error);
                                        }
                                    }
                                }
                            }
                            Ok(())
                        })
                    })
                    .await;
                if let Err(error) = result {
                    Self::failure(&record, "/", error);
                }
            }
            Self::finish(&record);
            record.lock().model.clone()
        });
        if let Some(disconnect) = disconnect {
            let result = task.await.map_err(LibraryMutationService::task_error)?;
            disconnect.disarm();
            Ok(result)
        } else {
            Ok(initial)
        }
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
            record.model.finished_at = Some(Nullable::Present(Timestamp::now()));
        });
        model
    }

    async fn prepare(&self, request: &models::EntryTransferRequest, moving: bool) -> Result<Transfer> {
        let library = Self::one_library(&request.sources)?;
        self.mutation.library(library, moving)?;
        let destination = &request.destination;
        let dst_library = destination.library_id.as_str();
        self.mutation.library(dst_library, true)?;
        let conflict = LibraryMutationService::conflict(request.conflict);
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
            let dst = self.mutation.target(dst_library, &dst).await?.inspect().await?;
            let source = self.mutation.select(library, &src_path, folder, moving).await?;
            if source.resolved.path().rank() == 0 {
                let source_path = Path::new(source.resolved.path().iter().next().unwrap_or_default());
                let source_canonical = tokio::fs::canonicalize(source_path).await.map_err(LibraryMutationService::io_error)?;
                let dst_local = dst.path();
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
                if conflict == ConflictPolicy::Overwrite && dst.is_directory() && !same && source_canonical.starts_with(&dst_canonical) {
                    return Err(Error::new(ErrorKind::InvalidInput).with_message("replacement would remove its own source"));
                }
                if (same && !duplicate) || (folder && !same && dst_canonical.starts_with(&source_canonical)) || parent_inside_source {
                    return Err(Error::new(ErrorKind::InvalidInput).with_message("destination cannot be the source or a descendant"));
                }
            }
            pairs.push(TransferPair {
                src: src_path,
                source,
                dst,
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

    fn transfer_record(&self, transfer: &Transfer) -> Arc<Mutex<OperationRecord>> {
        let kind = if transfer.moving { models::OperationKind::Move } else { models::OperationKind::Copy };
        let record = self.create(&transfer.src_library, kind);
        {
            let mut record = record.lock();
            record.model.destination_library_id = Some(transfer.dst_library.clone());
            record.model.result_entries = Some(Vec::new());
        }
        record
    }

    fn transfer_entry<'a>(
        &'a self,
        scope: &'a mut LibraryMutation,
        transfer: &'a Transfer,
        pair: &'a TransferPair,
        record: &'a Arc<Mutex<OperationRecord>>,
    ) -> Pin<Box<dyn Future<Output = Result<Option<models::FileSystemEntry>>> + Send + 'a>> {
        Box::pin(async move {
            Self::check_cancel(record)?;
            let source = &pair.source;
            let target = &pair.dst;
            let rename = transfer.moving && transfer.src_library == transfer.dst_library;
            let merge = rename && pair.folder && transfer.conflict == ConflictPolicy::Overwrite && target.is_directory();
            if pair.folder && (!rename || merge) {
                let Some((dir, merged)) = scope.directory(source, target, transfer.moving, transfer.conflict).await? else {
                    Self::skipped(record);
                    return Ok(None);
                };
                let result = self.mutation.entry(&transfer.dst_library, &dir.path()?).await?;
                Self::processed(record);
                for (relative, child) in self.children(source, &pair.src).await? {
                    Self::check_cancel(record)?;
                    let result = async {
                        let child = child?;
                        let name = child.resolved.path().file_name().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
                        let dst = dir.child(name)?.inspect().await?;
                        let entry = child.resolved.get_entry(WorkClass::Foreground).await?;
                        let folder = matches!(entry.detail, FsEntryDetail::Dir { .. });
                        let child_pair = TransferPair {
                            src: relative.clone(),
                            source: child,
                            dst,
                            folder,
                        };
                        self.transfer_entry(scope, transfer, &child_pair, record).await
                    }
                    .await;
                    if let Err(error) = result {
                        if *error.kind() == ErrorKind::Cancelled {
                            return Err(error);
                        }
                        Self::failure(record, &relative, error);
                    }
                }
                if transfer.moving {
                    let mut remaining = source.resolved.find_entries(false, WorkClass::Foreground).await?;
                    if remaining.next().await.is_none() {
                        scope.leave_folder(source, &dir, merged).await?;
                    }
                }
                return Ok(Some(result));
            }
            if !rename {
                let parent = target.path().parent().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
                let sweep = transfer.swept.lock().insert(parent.to_path_buf());
                if sweep {
                    scope.sweep(&LibraryMutationService::nested(parent)?).await?;
                }
            }
            let Some(dst) = scope.transfer(source, target, transfer.moving, transfer.conflict).await? else {
                Self::skipped(record);
                return Ok(None);
            };
            Self::processed(record);
            Ok(Some(self.mutation.entry(&transfer.dst_library, &dst).await?))
        })
    }

    async fn children(&self, source: &Source, relative: &str) -> Result<Vec<(String, Result<Source>)>> {
        let mut children = Vec::new();
        if source.resolved.path().rank() == 0 {
            let mut entries = tokio::fs::read_dir(source.resolved.path().iter().next().unwrap_or_default())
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
                    source
                        .child(source.resolved.at(path.to_str().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?)?, &name)
                        .await
                }
                .await;
                children.push((relative, result));
            }
        } else {
            let mut entries = source.resolved.find_entries(false, WorkClass::Foreground).await?;
            while let Some(entry) = entries.next().await {
                let entry = entry?;
                let name = entry.path.file_name().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
                let relative = format!("{}/{name}", relative.trim_end_matches('/'));
                let result = if matches!(entry.detail, FsEntryDetail::Link { .. }) {
                    Err(Error::new(ErrorKind::UnsupportedType).with_message("cannot traverse a symbolic link"))
                } else {
                    source.child(source.resolved.at(entry.path.iter().last().unwrap_or_default())?, name).await
                };
                children.push((relative, result));
            }
        }
        children.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(children)
    }

    fn delete_tree<'a>(
        &'a self,
        scope: &'a mut LibraryMutation,
        source: &'a Source,
        relative: &'a str,
        record: &'a Arc<Mutex<OperationRecord>>,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
        Box::pin(async move {
            Self::check_cancel(record)?;
            let entry = source.resolved.get_entry(WorkClass::Foreground).await?;
            if matches!(entry.detail, FsEntryDetail::Dir { .. }) {
                let mut failed = false;
                for (relative, child) in self.children(source, relative).await? {
                    Self::check_cancel(record)?;
                    let result = async { self.delete_tree(scope, &child?, &relative, record).await }.await;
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
            }
            scope.remove(source).await?;
            Self::processed(record);
            Ok(())
        })
    }

    fn create(&self, library: &str, kind: models::OperationKind) -> Arc<Mutex<OperationRecord>> {
        self.reap();
        let id = format!("op_{}", self.ids.lock().create());
        let record = Arc::new(Mutex::new(OperationRecord {
            model: models::Operation::new(id.clone(), kind, models::OperationStatus::Pending, library.to_string(), 0, 0, Vec::new(), Timestamp::now()),
            cancel: CancellationToken::new(),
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

    fn check_cancel(record: &Mutex<OperationRecord>) -> Result<()> {
        if record.lock().cancel.is_cancelled() {
            return Err(Error::new(ErrorKind::Cancelled));
        }
        Ok(())
    }

    fn processed(record: &Mutex<OperationRecord>) {
        record.lock().model.processed_count += 1;
    }

    fn skipped(record: &Mutex<OperationRecord>) {
        record.lock().model.skipped_count += 1;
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
    fn finish(record: &Arc<Mutex<OperationRecord>>) {
        let mut record = record.lock();
        record.model.status = if record.cancel.is_cancelled() {
            models::OperationStatus::Cancelled
        } else if record.model.failed_entries.is_empty() {
            models::OperationStatus::Succeeded
        } else {
            models::OperationStatus::Failed
        };
        record.model.finished_at = Some(Nullable::Present(Timestamp::now()));
    }

    fn reap(&self) {
        let before = Timestamp::now() - SignedDuration::from_hours(1);
        self.operations.lock().retain(|_, record| match &record.lock().model.finished_at {
            Some(Nullable::Present(time)) => *time > before,
            _ => true,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
    async fn mutation_publication_cancellation_while_waiting_for_commit_test() -> TestResult {
        let (_dir, state) = crate::service::mutation::tests::state().await?;
        let root = &state.conf.libraries[0].path;
        std::fs::write(root.join("source"), b"data")?;
        let request = request("/source", false, serde_json::json!({"path":"/target"}), "fail")?;
        let guard = state.mutation.hold_commit().await;
        let operation = state.operations.copy(&request).await?;
        // The staging path appears before the blocking creation task hands the file to the copy.
        tokio::time::timeout(std::time::Duration::from_secs(5), state.mutation.copy_prepared.notified()).await?;
        state.operations.cancel(&operation.id)?;
        let result = completed(&state, &operation.id).await?;
        drop(guard);
        assert_eq!(result.status, models::OperationStatus::Cancelled);
        assert!(!root.join("target").exists());
        assert_eq!(std::fs::read_dir(root)?.count(), 1);
        Ok(())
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
        // Cancellation drops the staging file of the partial copy, and that removal is best effort, so it
        // may trail the Cancelled status on a loaded machine. Wait for the destination to settle.
        let mut names: Vec<String> = Vec::new();
        let settled = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                names = std::fs::read_dir(root.join("destination"))?
                    .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
                    .collect::<std::io::Result<Vec<_>>>()?;
                names.sort();
                if names == ["000-done.txt"] {
                    return Ok::<_, Error>(());
                }
                tokio::task::yield_now().await;
            }
        })
        .await;
        match settled {
            Ok(result) => result?,
            Err(_) => panic!("destination kept more than the published entry: {names:?}"),
        }
        Ok(())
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
        state.operations.record(&operation.id)?.lock().model.finished_at = Some(Nullable::Present(Timestamp::now() - SignedDuration::from_hours(2)));
        assert_eq!(state.operations.get(&operation.id).unwrap_err().kind(), &ErrorKind::NotFound);
        Ok(())
    }
}
