use std::{path::PathBuf, sync::Arc, time::Duration};

use omnius_core_base::{
    clock::ClockUtc,
    tsid::{TsidProvider, TsidProviderImpl},
};
use omnius_pxna_engine::service::{ArchiveRuntime, ConflictPolicy, LocalStorageDriver, Publish, StorageService, WorkBudget};
use rand::{SeedableRng as _, rngs::ChaCha20Rng};
use testresult::TestResult;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::{
    config::LibraryConfig,
    service::mutation::{LibraryChange, LibraryChangeObserver, NewFolder},
};

const LIBRARY: &str = "test";

/// Keeps what the dispatcher delivers, as short descriptions in the order of delivery.
struct Recorder {
    changes: Arc<Mutex<Vec<String>>>,
    completed: Arc<std::sync::atomic::AtomicUsize>,
}

impl Recorder {
    fn describe(change: &LibraryChange) -> String {
        let path = |at: &crate::service::mutation::ChangeEndpoint| at.requested().path.clone();
        match change {
            LibraryChange::FileCreated(at) => format!("FileCreated {}", path(at)),
            LibraryChange::FileModified(at) => format!("FileModified {}", path(at)),
            LibraryChange::FileDeleted(at) => format!("FileDeleted {}", path(at)),
            LibraryChange::FolderCreated(at) => format!("FolderCreated {}", path(at)),
            LibraryChange::FolderDeleted(at) => format!("FolderDeleted {}", path(at)),
            LibraryChange::Moved { from, to, replaced, .. } => format!("Moved {} -> {}{}", path(from), path(to), if *replaced { " (replaced)" } else { "" }),
            LibraryChange::FolderMoved { from, to, merged } => format!("FolderMoved {} -> {}{}", path(from), path(to), if *merged { " (merged)" } else { "" }),
        }
    }
}

impl LibraryChangeObserver for Recorder {
    type State = ();

    async fn on_change(&mut self, _state: &mut Self::State, change: &LibraryChange) {
        self.changes.lock().push(Self::describe(change));
    }

    async fn on_complete(&mut self, _state: Self::State) {
        self.completed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    service: LibraryMutationService,
    changes: Arc<Mutex<Vec<String>>>,
    completed: Arc<std::sync::atomic::AtomicUsize>,
}

impl Fixture {
    async fn new() -> TestResult<Self> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("library");
        std::fs::create_dir(&root)?;
        let tsid: Arc<Mutex<dyn TsidProvider + Send + Sync>> = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16)));
        let budget = Arc::new(WorkBudget::default());
        let storage = Arc::new(StorageService::new(
            Arc::new(LocalStorageDriver::new(tsid, budget.clone())),
            Arc::new(ArchiveRuntime::new(Default::default(), budget)?),
        ));
        let library = LibraryConfig {
            id: LIBRARY.to_string(),
            name: "Test".to_string(),
            path: root.clone(),
            readonly: false,
        };
        let changes = Arc::new(Mutex::new(Vec::new()));
        let completed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let dispatcher = Arc::new(LibraryChangeDispatcher::new());
        dispatcher.observe(
            "recorder",
            Recorder {
                changes: changes.clone(),
                completed: completed.clone(),
            },
        );
        let service = LibraryMutationService::new(&[library], storage, 4, dispatcher);
        Ok(Self {
            _dir: dir,
            root,
            service,
            changes,
            completed,
        })
    }

    fn recorded(&self) -> Vec<String> {
        self.changes.lock().clone()
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    /// Stages `content` next to `relative`, as a write does before it publishes.
    async fn staged(&self, relative: &str, content: &[u8]) -> Result<StagingFile> {
        let (_, mut staging) = self.service.staging(LIBRARY, relative, ConflictPolicy::Overwrite).await?;
        staging.write_all(content).await?;
        Ok(staging)
    }

    /// Makes the next commit stop under the lock, and gives the means to know it has and to let it go on.
    fn hold_next_commit(&self) -> Arc<CommitGate> {
        let gate = Arc::new(CommitGate {
            reached: tokio::sync::Notify::new(),
            release: tokio::sync::Semaphore::new(0),
        });
        *self.service.shared.gate.lock() = Some(gate.clone());
        gate
    }

    fn staging_files(&self, relative: &str) -> usize {
        std::fs::read_dir(self.path(relative))
            .map(|entries| entries.flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with(".pxna-tmp-")).count())
            .unwrap_or(0)
    }

    async fn run<T, F, Fut>(&self, work: F) -> Result<T>
    where
        F: FnOnce(LibraryMutation) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        self.service.execute(&CancellationToken::new(), work).await
    }
}

#[tokio::test]
async fn mutation_scope_records_each_commit_once_and_in_order_test() -> TestResult {
    let fixture = Fixture::new().await?;
    let fixture = &fixture;
    fixture
        .run(|scope| async move {
            scope.make_dir(LIBRARY, &fixture.path("a")).await?;
            let staging = fixture
                .staged("a/f.txt", b"first")
                .await
                .map_err(|error| Error::new(ErrorKind::UnexpectedError).with_message(error.to_string()))?;
            scope.publish(LIBRARY, &fixture.path("a/f.txt"), staging, ConflictPolicy::Fail).await?;
            scope
                .rename(LIBRARY, &fixture.path("a/f.txt"), LIBRARY, &fixture.path("a/g.txt"), ConflictPolicy::Fail, false)
                .await?;
            scope.remove_file(LIBRARY, &fixture.path("a/g.txt")).await?;
            scope.remove_dir(LIBRARY, &fixture.path("a")).await
        })
        .await?;

    assert_eq!(
        fixture.recorded(),
        [
            "FolderCreated /a",
            "FileCreated /a/f.txt",
            "Moved /a/f.txt -> /a/g.txt",
            "FileDeleted /a/g.txt",
            "FolderDeleted /a"
        ]
    );
    assert_eq!(
        fixture.completed.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the operation completes once, after its last change"
    );
    Ok(())
}

#[tokio::test]
async fn mutation_scope_tells_a_creation_a_replacement_and_a_conflict_name_apart_test() -> TestResult {
    let fixture = Fixture::new().await?;
    let fixture = &fixture;
    std::fs::write(fixture.path("old.txt"), b"old")?;
    let (vacant, replaced, aliased) = (
        fixture.staged("new.txt", b"1").await?,
        fixture.staged("old.txt", b"2").await?,
        fixture.staged("old.txt", b"3").await?,
    );
    let published = fixture
        .run(|scope| async move {
            let a = scope.publish(LIBRARY, &fixture.path("new.txt"), vacant, ConflictPolicy::Overwrite).await?;
            let b = scope.publish(LIBRARY, &fixture.path("old.txt"), replaced, ConflictPolicy::Overwrite).await?;
            let c = scope.publish(LIBRARY, &fixture.path("old.txt"), aliased, ConflictPolicy::Rename).await?;
            Ok((a, b, c))
        })
        .await?;

    assert_eq!(fixture.recorded(), ["FileCreated /new.txt", "FileModified /old.txt", "FileCreated /old (1).txt"]);
    assert!(
        matches!(published.2, Publish::Published { ref dst, replaced: false } if dst.ends_with("old (1).txt")),
        "the actual name is the one recorded"
    );
    Ok(())
}

#[tokio::test]
async fn mutation_scope_a_skip_and_a_failure_record_nothing_test() -> TestResult {
    let fixture = Fixture::new().await?;
    let fixture = &fixture;
    std::fs::create_dir(fixture.path("full"))?;
    std::fs::write(fixture.path("full/inside.txt"), b"x")?;
    std::fs::write(fixture.path("kept.txt"), b"kept")?;
    let skipped = fixture.staged("kept.txt", b"other").await?;
    let outcome = fixture
        .run(|scope| async move {
            let skip = scope.publish(LIBRARY, &fixture.path("kept.txt"), skipped, ConflictPolicy::Skip).await?;
            let not_empty = scope.remove_dir(LIBRARY, &fixture.path("full")).await;
            let missing = scope.remove_file(LIBRARY, &fixture.path("missing.txt")).await;
            Ok((skip, not_empty.is_err(), missing.is_err()))
        })
        .await?;

    assert_eq!(outcome, (Publish::Skipped, true, true));
    assert!(fixture.recorded().is_empty(), "{:?}", fixture.recorded());
    assert_eq!(std::fs::read(fixture.path("kept.txt"))?, b"kept");
    assert_eq!(fixture.staging_files("."), 0, "the staging file of a skipped publication is discarded");
    Ok(())
}

#[tokio::test]
async fn mutation_scope_a_cancelled_operation_commits_nothing_and_leaves_no_staging_test() -> TestResult {
    let fixture = Fixture::new().await?;
    let fixture = &fixture;
    std::fs::write(fixture.path("source.txt"), b"source")?;
    let cancel = CancellationToken::new();
    cancel.cancel();
    let source = LibraryMutationService::nested(&fixture.path("source.txt"))?;
    let outcome = fixture
        .service
        .execute(&cancel, |scope| async move {
            let folder = scope.make_dir(LIBRARY, &fixture.path("dir")).await.err().map(|error| error.kind().clone());
            let copy = scope
                .copy_file(&source, LIBRARY, &fixture.path("copy.txt"), ConflictPolicy::Fail)
                .await
                .err()
                .map(|error| error.kind().clone());
            Ok((folder, copy))
        })
        .await?;

    assert_eq!(outcome, (Some(ErrorKind::Cancelled), Some(ErrorKind::Cancelled)));
    assert!(!fixture.path("dir").exists() && !fixture.path("copy.txt").exists());
    assert_eq!(fixture.staging_files("."), 0);
    assert!(fixture.recorded().is_empty());
    Ok(())
}

#[tokio::test]
async fn mutation_scope_a_cancellation_while_a_commit_waits_stops_it_test() -> TestResult {
    let fixture = Fixture::new().await?;
    let fixture = &fixture;
    let gate = fixture.hold_next_commit();
    let cancel = CancellationToken::new();
    let waiting = {
        let (service, root, cancel) = (fixture.service.clone(), fixture.path("dir"), cancel.clone());
        tokio::spawn(async move { service.execute(&cancel, |scope| async move { scope.make_dir(LIBRARY, &root).await }).await })
    };
    gate.reached.notified().await;
    cancel.cancel();
    gate.release.add_permits(1);

    assert_eq!(waiting.await?.err().map(|error| error.kind().clone()), Some(ErrorKind::Cancelled));
    assert!(!fixture.path("dir").exists(), "nothing had changed when the cancellation came");
    assert!(fixture.recorded().is_empty());
    Ok(())
}

#[tokio::test]
async fn mutation_scope_a_cancellation_while_a_commit_waits_for_room_in_a_queue_stops_it_test() -> TestResult {
    let fixture = Fixture::new().await?;
    let fixture = &fixture;
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let outcome = fixture
        .service
        .execute(&cancel, |scope| async move {
            // Take every slot that a commit could use, so that the next commit has to wait for room.
            let mut held = Vec::new();
            loop {
                let mut reserve = Box::pin(fixture.service.shared.dispatcher.reserve());
                match futures::poll!(reserve.as_mut()) {
                    std::task::Poll::Ready(slots) => held.push(slots?),
                    std::task::Poll::Pending => break,
                }
            }
            let dir = fixture.path("dir");
            let mut waiting = Box::pin(scope.make_dir(LIBRARY, &dir));
            assert!(futures::poll!(waiting.as_mut()).is_pending(), "the commit waits for room in the queue");
            token.cancel();
            let result = tokio::time::timeout(Duration::from_secs(10), waiting)
                .await
                .map_err(|error| Error::from_error(error, ErrorKind::Timeout))?;
            drop(held);
            Ok(result)
        })
        .await?;

    assert_eq!(outcome.err().map(|error| error.kind().clone()), Some(ErrorKind::Cancelled));
    assert!(
        !fixture.path("dir").exists() && fixture.recorded().is_empty(),
        "nothing had changed when the cancellation came"
    );
    Ok(())
}

#[tokio::test]
async fn mutation_scope_a_cancellation_after_the_effect_started_does_not_stop_or_unrecord_it_test() -> TestResult {
    let fixture = Fixture::new().await?;
    let fixture = &fixture;
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    fixture
        .service
        .execute(&cancel, |scope| async move {
            let dir = fixture.path("dir");
            let at = scope.endpoint(LIBRARY, &dir)?;
            let nested = LibraryMutationService::nested(&dir)?;
            scope
                .commit(move |shared| async move {
                    // The cancellation comes while the effect is running.
                    token.cancel();
                    shared.storage.make_dir(&nested).await?;
                    Ok(commit::Effect::changed((), LibraryChange::FolderCreated(at)))
                })
                .await
        })
        .await?;

    assert!(fixture.path("dir").is_dir());
    assert_eq!(fixture.recorded(), ["FolderCreated /dir"], "the effect that had started is recorded once");
    Ok(())
}

#[tokio::test]
async fn mutation_scope_a_dropped_caller_still_records_the_commit_it_started_test() -> TestResult {
    let fixture = Fixture::new().await?;
    let fixture = &fixture;
    let gate = fixture.hold_next_commit();
    let caller = {
        let (service, dir) = (fixture.service.clone(), fixture.path("dir"));
        tokio::spawn(async move { service.execute(&CancellationToken::new(), |scope| async move { scope.make_dir(LIBRARY, &dir).await }).await })
    };
    gate.reached.notified().await;
    // The request is gone while its commit holds the lock.
    caller.abort();
    assert!(caller.await.is_err());
    gate.release.add_permits(1);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while fixture.completed.load(std::sync::atomic::Ordering::SeqCst) == 0 {
        assert!(tokio::time::Instant::now() < deadline, "the operation never completed");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(fixture.path("dir").is_dir());
    assert_eq!(fixture.recorded(), ["FolderCreated /dir"], "the effect is recorded exactly once");
    assert_eq!(fixture.completed.load(std::sync::atomic::Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn mutation_scope_replacing_a_folder_that_gains_an_entry_keeps_the_removals_and_the_new_entry_test() -> TestResult {
    let fixture = Fixture::new().await?;
    let fixture = &fixture;
    std::fs::create_dir(fixture.path("dst"))?;
    std::fs::write(fixture.path("dst/a"), b"a")?;
    std::fs::write(fixture.path("dst/b"), b"b")?;
    let gate = fixture.hold_next_commit();
    let replacing = {
        let (service, dst) = (fixture.service.clone(), fixture.path("dst"));
        tokio::spawn(async move {
            service
                .execute(&CancellationToken::new(), |scope| async move { scope.remove_tree(LIBRARY, &dst).await })
                .await
        })
    };
    // The folder has been listed once and no entry has been removed yet.
    gate.reached.notified().await;
    std::fs::write(fixture.path("dst/c"), b"another operation")?;
    gate.release.add_permits(1);

    assert!(replacing.await?.is_err(), "the folder is not empty, so it is not removed");
    let mut recorded = fixture.recorded();
    recorded.sort();
    assert_eq!(
        recorded,
        ["FileDeleted /dst/a", "FileDeleted /dst/b"],
        "every removal made stays recorded, and nothing else"
    );
    assert_eq!(std::fs::read(fixture.path("dst/c"))?, b"another operation", "the entry that arrived survives");
    assert!(!fixture.path("dst/a").exists() && !fixture.path("dst/b").exists());
    Ok(())
}

#[tokio::test]
async fn mutation_scope_a_folder_that_leaves_is_one_change_and_a_merge_creates_nothing_test() -> TestResult {
    let fixture = Fixture::new().await?;
    let fixture = &fixture;
    std::fs::create_dir_all(fixture.path("src"))?;
    std::fs::create_dir_all(fixture.path("dst"))?;
    let outcomes = fixture
        .run(|scope| async move {
            let merged = scope.new_folder(LIBRARY, &fixture.path("dst"), ConflictPolicy::Overwrite).await?;
            scope.leave_folder(LIBRARY, &fixture.path("src"), LIBRARY, &fixture.path("dst"), true).await?;
            let skipped = scope.new_folder(LIBRARY, &fixture.path("dst"), ConflictPolicy::Skip).await?;
            let renamed = scope.new_folder(LIBRARY, &fixture.path("dst"), ConflictPolicy::Rename).await?;
            let fresh = scope.new_folder(LIBRARY, &fixture.path("fresh"), ConflictPolicy::Fail).await?;
            let failed = scope
                .new_folder(LIBRARY, &fixture.path("dst"), ConflictPolicy::Fail)
                .await
                .err()
                .map(|error| error.kind().clone());
            Ok((merged, skipped, renamed, fresh, failed))
        })
        .await?;

    assert_eq!(
        outcomes,
        (
            NewFolder::Merged(fixture.path("dst")),
            NewFolder::Skipped,
            NewFolder::Created(fixture.path("dst (1)")),
            NewFolder::Created(fixture.path("fresh")),
            Some(ErrorKind::AlreadyExists)
        )
    );
    assert_eq!(
        fixture.recorded(),
        ["FolderMoved /src -> /dst (merged)", "FolderCreated /dst (1)", "FolderCreated /fresh"],
        "merging into a folder, skipping and failing record nothing; the source folder is one change"
    );
    assert!(!fixture.path("src").exists());
    Ok(())
}

#[tokio::test]
async fn mutation_scope_refuses_a_write_after_shutdown_and_reports_it_test() -> TestResult {
    let fixture = Fixture::new().await?;
    let fixture = &fixture;
    fixture.service.shared.dispatcher.shutdown(Duration::from_secs(10)).await?;

    let refused = fixture.run(|scope| async move { scope.make_dir(LIBRARY, &fixture.path("late")).await }).await;
    assert!(refused.is_err());
    assert!(!fixture.path("late").exists(), "a refused operation changes nothing");
    Ok(())
}
