use std::{collections::HashMap, sync::Arc};

use jiff::{SignedDuration, Timestamp};
use omnius_core_base::tsid::TsidProvider;
use omnius_pxna_engine::{
    model::Entry,
    service::{DeleteRequest, PreparedDelete, PreparedTransfer, ScanHandle, TransferRequest, TreeWalker, WalkControl, WalkListener},
};
use tokio_util::sync::CancellationToken;

use crate::prelude::*;

mod state;

pub use state::*;

struct OperationRecord {
    state: OperationState,
    cancel: CancellationToken,
    /// The progress of the timeline scan that a `timelineScan` follows, which identifies the scan.
    scan: Option<Arc<std::sync::atomic::AtomicU64>>,
}

/// What a walk reports, written into the record of its Operation as it goes.
struct RecordListener(Arc<Mutex<OperationRecord>>);

impl WalkListener for RecordListener {
    fn processed(&self) {
        self.0.lock().state.processed_count += 1;
    }

    fn skipped(&self) {
        self.0.lock().state.skipped_count += 1;
    }

    fn failed(&self, path: &str, error: &Arc<omnius_pxna_engine::Error>) {
        self.0.lock().state.failed_entries.push(EntryFailure {
            path: path.to_string(),
            cause: FailureCause::Error(error.clone()),
        });
    }

    fn entry(&self, entry: &Entry) {
        self.0.lock().state.result_entries.get_or_insert_with(Vec::new).push(entry.clone());
    }
}

/// Tracks Operations: it allocates their IDs, starts the walks in the background, keeps their progress and results, and forwards cancellation.
/// The walk itself is the engine's.
pub struct OperationService {
    walker: TreeWalker,
    ids: Arc<Mutex<dyn TsidProvider + Send + Sync>>,
    operations: Mutex<HashMap<String, Arc<Mutex<OperationRecord>>>>,
    permits: Arc<tokio::sync::Semaphore>,
}

impl OperationService {
    pub fn new(walker: TreeWalker, ids: Arc<Mutex<dyn TsidProvider + Send + Sync>>) -> Arc<Self> {
        let service = Arc::new(Self {
            walker,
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

    pub fn get(&self, id: &str) -> Result<OperationState> {
        self.reap();
        Ok(self.record(id)?.lock().state.clone())
    }

    pub fn list(&self) -> Vec<OperationState> {
        self.reap();
        let mut operations = self.operations.lock().values().map(|record| record.lock().state.clone()).collect::<Vec<_>>();
        operations.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| a.id.cmp(&b.id)));
        operations
    }

    pub fn cancel(&self, id: &str) -> Result<OperationState> {
        let record = self.record(id)?;
        let mut record = record.lock();
        // A timeline scan runs to its end, so cancelling it answers its state.
        if record.state.kind == OperationKind::TimelineScan {
            return Ok(record.state.clone());
        }
        if matches!(record.state.status, OperationStatus::Pending | OperationStatus::Running) {
            record.cancel.cancel();
            if record.state.status == OperationStatus::Pending {
                record.state.status = OperationStatus::Cancelled;
                record.state.finished_at = Some(Timestamp::now());
            }
        }
        Ok(record.state.clone())
    }

    pub async fn copy(self: &Arc<Self>, request: &TransferRequest) -> Result<OperationState> {
        let walk = self.walker.prepare_transfer(request, false).await?;
        Ok(self.start_transfer(walk))
    }

    /// One source moving within its Library is renamed before the response, so its Operation is already terminal.
    pub async fn move_entries(self: &Arc<Self>, request: &TransferRequest) -> Result<OperationState> {
        let walk = self.walker.prepare_transfer(request, true).await?;
        if !walk.is_single_rename() {
            return Ok(self.start_transfer(walk));
        }
        let record = self.transfer_record(&walk);
        // The Operation is listed from here, so a cancel can come in before it starts.
        if Self::begin(&record) {
            self.walker.transfer(&walk, Self::control(&record)).await;
        }
        self.finish(&record);
        Ok(record.lock().state.clone())
    }

    /// One file, or folders without `recursive`, are deleted before the response; anything else runs in the background.
    pub async fn delete_entries(self: &Arc<Self>, request: &DeleteRequest) -> Result<OperationState> {
        let walk = self.walker.prepare_delete(request).await?;
        let record = self.create(walk.library(), OperationKind::Delete);
        if walk.is_small() {
            if Self::begin(&record) {
                self.walker.delete(&walk, Self::control(&record)).await;
            }
            self.finish(&record);
            return Ok(record.lock().state.clone());
        }
        let state = record.lock().state.clone();
        self.spawn_delete(record, walk);
        Ok(state)
    }

    /// An Operation that follows a timeline scan of `library`. A scan that an Operation already follows answers that Operation.
    pub fn follow_scan(self: &Arc<Self>, library: &str, scan: ScanHandle) -> OperationState {
        self.reap();
        let followed = self.operations.lock().values().find_map(|record| {
            let record = record.lock();
            record
                .scan
                .as_ref()
                .is_some_and(|progress| Arc::ptr_eq(progress, &scan.progress))
                .then(|| record.state.clone())
        });
        if let Some(model) = followed {
            return model;
        }
        let record = self.create(library, OperationKind::TimelineScan);
        let model = {
            let mut record = record.lock();
            record.scan = Some(scan.progress.clone());
            record.state.status = OperationStatus::Running;
            record.state.clone()
        };
        tokio::spawn(async move {
            let ScanHandle { progress, mut finished } = scan;
            let outcome = loop {
                record.lock().state.processed_count = progress.load(std::sync::atomic::Ordering::Relaxed);
                if let Some(outcome) = finished.borrow_and_update().clone() {
                    break outcome;
                }
                tokio::select! {
                    changed = finished.changed() => if changed.is_err() { break Err(ErrorKind::UnexpectedError) },
                    _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
                }
            };
            let mut record = record.lock();
            record.state.processed_count = progress.load(std::sync::atomic::Ordering::Relaxed);
            record.state.status = match outcome {
                Ok(()) => OperationStatus::Succeeded,
                Err(_) => {
                    record.state.failed_entries.push(EntryFailure {
                        path: "/".to_string(),
                        cause: FailureCause::ScanFailed,
                    });
                    OperationStatus::Failed
                }
            };
            record.state.finished_at = Some(Timestamp::now());
        });
        model
    }

    fn transfer_record(&self, walk: &PreparedTransfer) -> Arc<Mutex<OperationRecord>> {
        let (src_library, dst_library) = walk.libraries();
        let kind = if walk.is_move() { OperationKind::Move } else { OperationKind::Copy };
        let record = self.create(src_library, kind);
        {
            let mut record = record.lock();
            record.state.destination_library_id = Some(dst_library.to_string());
            record.state.result_entries = Some(Vec::new());
        }
        record
    }

    fn control(record: &Arc<Mutex<OperationRecord>>) -> WalkControl {
        let cancel = record.lock().cancel.clone();
        WalkControl::new(cancel).with_listener(Arc::new(RecordListener(record.clone())))
    }

    fn start_transfer(self: &Arc<Self>, walk: PreparedTransfer) -> OperationState {
        let record = self.transfer_record(&walk);
        let state = record.lock().state.clone();
        let service = self.clone();
        tokio::spawn(async move {
            let place = service.wait_for_a_place(&record).await;
            if place.is_some() {
                service.walker.transfer(&walk, Self::control(&record)).await;
            }
            service.finish(&record);
        });
        state
    }

    fn spawn_delete(self: &Arc<Self>, record: Arc<Mutex<OperationRecord>>, walk: PreparedDelete) {
        let service = self.clone();
        tokio::spawn(async move {
            let place = service.wait_for_a_place(&record).await;
            if place.is_some() {
                service.walker.delete(&walk, Self::control(&record)).await;
            }
            service.finish(&record);
        });
    }

    /// Waits for one of the places that bound the walks running at once, and moves the Operation to running while the place is held.
    /// It is `None` when the Operation was cancelled while it waited.
    async fn wait_for_a_place(&self, record: &Arc<Mutex<OperationRecord>>) -> Option<tokio::sync::OwnedSemaphorePermit> {
        let cancel = record.lock().cancel.clone();
        let permit = tokio::select! { permit = self.permits.clone().acquire_owned() => permit.ok(), _ = cancel.cancelled() => None };
        let permit = permit?;
        Self::begin(record).then_some(permit)
    }

    fn create(&self, library: &str, kind: OperationKind) -> Arc<Mutex<OperationRecord>> {
        self.reap();
        let id = format!("op_{}", self.ids.lock().create());
        let record = Arc::new(Mutex::new(OperationRecord {
            state: OperationState::new(id.clone(), kind, library.to_string()),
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

    /// Moves a pending operation to running, unless it was cancelled while it waited.
    /// `cancel` runs under the same lock, so a cancelled operation never goes back to running.
    fn begin(record: &Mutex<OperationRecord>) -> bool {
        let mut record = record.lock();
        if record.cancel.is_cancelled() {
            return false;
        }
        record.state.status = OperationStatus::Running;
        true
    }

    /// Sets the terminal state. It runs after the walk has returned, so every observer has applied what the operation committed.
    fn finish(&self, record: &Arc<Mutex<OperationRecord>>) {
        let mut record = record.lock();
        record.state.status = if record.cancel.is_cancelled() {
            OperationStatus::Cancelled
        } else if record.state.failed_entries.is_empty() {
            OperationStatus::Succeeded
        } else {
            OperationStatus::Failed
        };
        record.state.finished_at = Some(Timestamp::now());
    }

    fn reap(&self) {
        let before = Timestamp::now() - SignedDuration::from_hours(1);
        self.operations.lock().retain(|_, record| match &record.lock().state.finished_at {
            Some(time) => *time > before,
            _ => true,
        });
    }
}

#[cfg(test)]
mod tests {
    use omnius_core_base::clock::ClockUtc;
    use omnius_pxna_engine::{
        model::{DisplayValues, EntryView, FolderSetting, Rating},
        service::{EntryRef, LibraryConfig},
    };
    use testresult::TestResult;

    use super::*;
    use crate::state::{
        DaemonState,
        tests::{TestRequests, state_with_libraries},
    };

    /// A copy or move of one source of the Library `test` to `destination`, which names `folderPath` or `path`.
    fn request(source: &str, folder: bool, mut destination: serde_json::Value, conflict: &str) -> Result<TransferRequest> {
        destination["libraryId"] = "test".into();
        Ok(TestRequests::transfer(&[("test", source, folder)], destination, conflict))
    }

    async fn completed(state: &crate::state::DaemonState, id: &str) -> Result<OperationState> {
        tokio::time::timeout(std::time::Duration::from_secs(60), async {
            loop {
                let operation = state.operations.get(id)?;
                if !matches!(operation.status, OperationStatus::Pending | OperationStatus::Running) {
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
        let (_dir, state) = crate::state::tests::state().await?;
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
            assert_eq!(operation.status, OperationStatus::Succeeded);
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
        let (_dir, state) = crate::state::tests::state().await?;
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
        let (_dir, state) = crate::state::tests::state().await?;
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
        let (_dir, state) = crate::state::tests::state().await?;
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
                if operation.status == OperationStatus::Cancelled {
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
    async fn cancel_as_the_permit_is_freed(state: &crate::state::DaemonState, start: impl AsyncFn() -> Result<OperationState>) -> TestResult {
        let permits = state.operations.permits.clone().acquire_many_owned(4).await?;
        let operation = start().await?;
        assert_eq!(operation.status, OperationStatus::Pending);
        let record = state.operations.record(&operation.id)?;
        // Let the task reach its wait for a permit.
        tokio::task::yield_now().await;
        assert_eq!(state.operations.cancel(&operation.id)?.status, OperationStatus::Cancelled);
        drop(permits);
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while Arc::strong_count(&record) > 2 {
                assert_eq!(state.operations.get(&operation.id)?.status, OperationStatus::Cancelled);
                tokio::task::yield_now().await;
            }
            Ok::<_, Error>(())
        })
        .await??;
        assert_eq!(state.operations.get(&operation.id)?.status, OperationStatus::Cancelled);
        Ok(())
    }

    // Moving one Entry within its Library and deleting one file run in the request, and a cancel can come in on another thread
    // between listing the Operation and starting it. That cannot be timed from a test, so `begin` is checked on its own.
    #[tokio::test]
    async fn a_cancelled_operation_does_not_begin_test() -> TestResult {
        let (_dir, state) = crate::state::tests::state().await?;
        let record = state.operations.create("test", OperationKind::Delete);
        let id = record.lock().state.id.clone();
        assert_eq!(state.operations.cancel(&id)?.status, OperationStatus::Cancelled);
        assert!(!OperationService::begin(&record));
        assert_eq!(state.operations.get(&id)?.status, OperationStatus::Cancelled);

        let record = state.operations.create("test", OperationKind::Move);
        assert!(OperationService::begin(&record));
        assert_eq!(record.lock().state.status, OperationStatus::Running);
        Ok(())
    }

    // Whether the task sees the permit or the cancellation first is random, so each operation is tried several times.
    #[tokio::test]
    async fn a_cancelled_copy_does_not_run_when_its_permit_is_freed_test() -> TestResult {
        let (_dir, state) = crate::state::tests::state().await?;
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
        let (_dir, state) = crate::state::tests::state().await?;
        let root = &state.conf.libraries[0].path;
        std::fs::create_dir(root.join("source"))?;
        std::fs::write(root.join("source/file.txt"), b"source")?;
        let request = DeleteRequest {
            targets: vec![EntryRef {
                library_id: "test".to_string(),
                path: "/source".to_string(),
                view: Some(EntryView::Folder),
            }],
            recursive: true,
        };
        for _ in 0..16 {
            cancel_as_the_permit_is_freed(&state, async || state.operations.delete_entries(&request).await).await?;
        }
        assert!(root.join("source/file.txt").exists());
        Ok(())
    }

    #[tokio::test]
    async fn pending_cancel_preserves_source_and_completed_retention_test() -> TestResult {
        let (_dir, state) = crate::state::tests::state().await?;
        let source = state.conf.libraries[0].path.join("source.txt");
        std::fs::write(&source, b"source")?;
        let permits = state.operations.permits.clone().acquire_many_owned(4).await?;
        let request = request("/source.txt", false, serde_json::json!({"path":"/destination.txt"}), "fail")?;
        let operation = state.operations.copy(&request).await?;
        assert_eq!(operation.status, OperationStatus::Pending);
        let cancelled = state.operations.cancel(&operation.id)?;
        assert_eq!(cancelled.status, OperationStatus::Cancelled);
        drop(permits);
        // The task writes the final state as it ends, so wait for it before the state is changed below.
        wait_for_task(&state.operations.record(&operation.id)?).await?;
        assert!(source.exists());
        assert!(!state.conf.libraries[0].path.join("destination.txt").exists());
        assert_eq!(state.operations.cancel(&operation.id)?.status, OperationStatus::Cancelled);
        state.operations.record(&operation.id)?.lock().state.finished_at = Some(Timestamp::now() - SignedDuration::from_hours(2));
        assert_eq!(state.operations.get(&operation.id).unwrap_err().kind(), &ErrorKind::NotFound);
        Ok(())
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_tracker_without_a_router_reports_partial_failures_and_delayed_cancellation_test() -> TestResult {
        let (_dir, state) = crate::state::tests::state().await?;
        let root = &state.conf.libraries[0].path;
        std::fs::create_dir(root.join("links"))?;
        std::fs::write(root.join("links/good.txt"), b"good")?;
        std::os::unix::fs::symlink("good.txt", root.join("links/link.txt"))?;

        let request = request("/links", true, serde_json::json!({"path": "/copied"}), "fail")?;
        let started = state.operations.copy(&request).await?;
        let operation = completed(&state, &started.id).await?;
        assert_eq!(operation.status, OperationStatus::Failed);
        assert_eq!(operation.processed_count, 2, "the folder and the file that could be copied");
        assert_eq!(operation.failed_entries.len(), 1);
        assert_eq!(operation.failed_entries[0].path, "/links/link.txt");
        assert!(
            matches!(&operation.failed_entries[0].cause, FailureCause::Error(error) if *error.kind() == ErrorKind::UnsupportedType),
            "the failure keeps the error and leaves its presentation to the transport"
        );
        assert_eq!(operation.result_entries.as_ref().map(Vec::len), Some(1));
        assert_eq!(std::fs::read(root.join("copied/good.txt"))?, b"good");

        let permits = state.operations.permits.clone().acquire_many_owned(4).await?;
        let waiting = state.operations.copy(&request).await?;
        assert_eq!(waiting.status, OperationStatus::Pending);
        let cancelled = state.operations.cancel(&waiting.id)?;
        assert_eq!(cancelled.status, OperationStatus::Cancelled);
        drop(permits);
        assert_eq!(state.operations.get(&waiting.id)?.status, OperationStatus::Cancelled);
        Ok(())
    }

    const USER: &str = "u1";

    /// Libraries over a temporary tree: `test`, `inner` rooted at its folder `inner`, and `other` beside it.
    /// The tests below check what an operation reports to the observers. What each observer then does with a change is tested in the engine.
    struct World {
        _dir: tempfile::TempDir,
        state: Arc<DaemonState>,
    }

    impl World {
        async fn new() -> TestResult<Self> {
            let (dir, state) = state_with_libraries(Default::default(), Arc::new(ClockUtc), |root| {
                let library = |id: &str, path: std::path::PathBuf| LibraryConfig {
                    id: id.to_string(),
                    name: id.to_string(),
                    path,
                    readonly: false,
                };
                vec![
                    library("test", root.to_path_buf()),
                    library("inner", root.join("inner")),
                    library("other", root.with_file_name("other")),
                ]
            })
            .await?;
            Ok(Self { _dir: dir, state })
        }

        /// Where the Library path `path`, such as `/a/b.jpg`, is on disk.
        fn disk(&self, library: &str, path: &str) -> std::path::PathBuf {
            let root = &self.state.conf.libraries.iter().find(|config| config.id == library).expect("a configured Library").path;
            path.split('/').filter(|segment| !segment.is_empty()).fold(root.clone(), |disk, segment| disk.join(segment))
        }

        /// Creates a file and rates it.
        async fn rated_file(&self, library: &str, path: &str) -> TestResult {
            let disk = self.disk(library, path);
            std::fs::create_dir_all(disk.parent().expect("a file has a folder"))?;
            std::fs::write(disk, path)?;
            self.rate(library, path).await
        }

        async fn rate(&self, library: &str, path: &str) -> TestResult {
            Ok(self.state.rating_tags.set_rating(USER, library, path, Some(Rating::Good)).await?)
        }

        async fn rated(&self, library: &str, path: &str) -> TestResult<bool> {
            Ok(self.state.rating_tags.rating(USER, library, path).await?.is_some())
        }

        async fn set_folder_setting(&self, library: &str, path: &str) -> TestResult {
            let setting = FolderSetting {
                library_id: library.to_string(),
                path: path.to_string(),
                display: DisplayValues::default(),
            };
            Ok(self.state.shelves.put_folder_setting(USER, &setting).await?)
        }

        /// The folders that have a setting, as `library:path`, sorted.
        async fn folder_settings(&self) -> TestResult<Vec<String>> {
            let settings = self.state.shelves.folder_settings(USER).await?;
            let mut folders = settings.iter().map(|setting| format!("{}:{}", setting.library_id, setting.path)).collect::<Vec<_>>();
            folders.sort();
            Ok(folders)
        }
    }

    #[tokio::test]
    async fn what_a_copy_replaces_loses_its_marks() -> TestResult {
        // A file that replaces a file is one change to it. A folder that replaces a file removes it first.
        for (source, folder) in [("/new.jpg", false), ("/dir", true)] {
            let world = World::new().await?;
            world.rated_file("test", "/new.jpg").await?;
            world.rated_file("test", "/dir/in.jpg").await?;
            world.rated_file("test", "/old.jpg").await?;

            let request = request(source, folder, serde_json::json!({"path": "/old.jpg"}), "overwrite")?;
            let operation = completed(&world.state, &world.state.operations.copy(&request).await?.id).await?;

            assert_eq!(operation.status, OperationStatus::Succeeded, "{source}");
            assert!(!world.rated("test", "/old.jpg").await?, "{source}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_merge_reports_what_moved_and_leaves_the_destination_folder_as_it_was() -> TestResult {
        let world = World::new().await?;
        world.rated_file("test", "/src/sub/a.jpg").await?;
        world.rated_file("test", "/dst/keep.jpg").await?;
        for path in ["/src", "/src/sub", "/dst"] {
            world.set_folder_setting("test", path).await?;
        }

        let request = request("/src", true, serde_json::json!({"path": "/dst"}), "overwrite")?;
        let operation = completed(&world.state, &world.state.operations.move_entries(&request).await?.id).await?;

        assert_eq!(operation.status, OperationStatus::Succeeded);
        assert!(world.rated("test", "/dst/sub/a.jpg").await?);
        assert!(world.rated("test", "/dst/keep.jpg").await?);
        assert_eq!(world.folder_settings().await?, ["test:/dst", "test:/dst/sub"]);
        Ok(())
    }

    // A skipped folder must keep its contents, or the move would lose them.
    #[tokio::test]
    async fn a_move_leaves_a_skipped_folder_where_it_is() -> TestResult {
        // A move within a Library is a rename. A move to another Library goes entry by entry.
        for library in ["test", "other"] {
            let world = World::new().await?;
            world.rated_file("test", "/a/x.jpg").await?;
            world.set_folder_setting("test", "/a").await?;
            let taken = world.disk(library, "/into/a");
            std::fs::create_dir_all(&taken)?;

            let destination = serde_json::json!({"libraryId": library, "folderPath": "/into"});
            let request = TestRequests::transfer(&[("test", "/a", true)], destination, "skip");
            let operation = completed(&world.state, &world.state.operations.move_entries(&request).await?.id).await?;

            assert_eq!((operation.status, operation.skipped_count), (OperationStatus::Succeeded, 1), "{library}");
            assert!(world.disk("test", "/a/x.jpg").is_file(), "{library}");
            assert_eq!(std::fs::read_dir(&taken)?.count(), 0, "{library}: the folder in the way is left as it was");
            assert!(world.rated("test", "/a/x.jpg").await?, "{library}");
            assert_eq!(world.folder_settings().await?, ["test:/a"], "{library}");
        }
        Ok(())
    }

    // A move that fails halfway must not lose the marks and settings of what stayed.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_partial_move_reports_only_what_left() -> TestResult {
        let world = World::new().await?;
        world.rated_file("test", "/data/done/a.jpg").await?;
        // A symbolic link cannot be moved, so it stays, and so does the folder that holds it.
        std::os::unix::fs::symlink("done", world.disk("test", "/data/link"))?;
        for path in ["/data", "/data/done"] {
            world.set_folder_setting("test", path).await?;
        }

        let destination = serde_json::json!({"libraryId": "other", "path": "/data"});
        let request = TestRequests::transfer(&[("test", "/data", true)], destination, "overwrite");
        let operation = completed(&world.state, &world.state.operations.move_entries(&request).await?.id).await?;

        assert_eq!(operation.status, OperationStatus::Failed);
        assert_eq!(operation.failed_entries.len(), 1);
        assert!(world.rated("other", "/data/done/a.jpg").await?);
        assert_eq!(world.folder_settings().await?, ["other:/data/done", "test:/data"]);
        Ok(())
    }

    #[tokio::test]
    async fn a_deletion_reaches_a_nested_library_that_sees_the_same_file() -> TestResult {
        let world = World::new().await?;
        world.rated_file("test", "/inner/a.jpg").await?;
        world.rate("inner", "/a.jpg").await?;

        let request = TestRequests::delete_files("test", &["/inner/a.jpg"]);
        let operation = world.state.operations.delete_entries(&request).await?;

        assert_eq!(operation.status, OperationStatus::Succeeded);
        assert!(!world.rated("inner", "/a.jpg").await?);
        Ok(())
    }
}
