//! The scope through which the daemon changes the tree under a Library, and the service that opens it
//! (Library Mutation Design §2).

use crate::model::Entry;
use std::{path::Path, sync::Arc};

use crate::{
    model::{FsEntryDetail, NestedPath, NestedPathBuf},
    service::{ConflictPolicy, ResolvedStoragePath, StagingFile, StorageService, WorkClass},
};
use tokio_util::sync::CancellationToken;

use crate::{
    prelude::*,
    service::library::LibraryConfig,
    service::{
        library::{EntryConverter, LibraryPathResolver, LibraryRelativePath},
        mutation::{LibraryChangeDispatcher, LibraryRoots, SharedOperation},
    },
};

mod commit;
mod files;
mod folders;

pub use folders::NewFolder;

/// What every operation shares.
struct Shared {
    libraries: Vec<LibraryConfig>,
    roots: LibraryRoots,
    resolver: LibraryPathResolver,
    /// Only the scope writes through it, so no write can skip the recording.
    storage: Arc<StorageService>,
    dispatcher: Arc<LibraryChangeDispatcher>,
    /// Orders the commits of every Library, which can expose the same directory.
    commit_lock: TokioMutex<()>,
}

/// Opens a [`LibraryMutation`] for each operation and answers the questions that need no scope.
#[derive(Clone)]
pub struct LibraryMutationService {
    shared: Arc<Shared>,
}

impl LibraryMutationService {
    pub(crate) fn new(libraries: &[LibraryConfig], storage: Arc<StorageService>, max_depth: usize, dispatcher: Arc<LibraryChangeDispatcher>) -> Self {
        Self {
            shared: Arc::new(Shared {
                libraries: libraries.to_vec(),
                roots: LibraryRoots::new(libraries),
                resolver: LibraryPathResolver::new(storage.clone(), max_depth),
                storage,
                dispatcher,
                commit_lock: TokioMutex::new(()),
            }),
        }
    }

    /// Runs `work` with the scope of one operation, and returns after every observer has applied what the operation committed.
    ///
    /// The scope records each commit as it happens, so a failure or a cancellation of `work` keeps the changes made until then.
    /// Cancelling `cancel` stops the preparation of the next commit, but never one that has started.
    /// If the caller drops the future, started commits still finish and the operation still completes.
    ///
    /// The scope is lent to `work` for the length of its future. The handle that keeps a commit alive stays inside the scope, so a caller cannot hold the
    /// operation open or commit after it ended.
    pub(crate) async fn execute<T, F>(&self, cancel: &CancellationToken, work: F) -> Result<T>
    where
        F: AsyncFnOnce(&LibraryMutation) -> Result<T>,
    {
        // Waiting for a place, and for room in the queues, ends with a cancellation.
        let operation = tokio::select! {
            biased;
            opened = self.shared.dispatcher.open() => opened?,
            _ = cancel.cancelled() => return Err(Error::new(ErrorKind::Cancelled)),
        };
        let scope = LibraryMutation {
            shared: self.shared.clone(),
            operation: operation.share(),
            cancel: cancel.clone(),
        };
        let result = work(&scope).await;
        // The operation completes once every handle to it is gone, so the scope goes before the wait for the observers.
        drop(scope);
        // A change that could not be applied must not be acknowledged, even if `work` did not fail.
        let applied = operation.finish().await;
        match (result, applied) {
            (Ok(value), Ok(())) => Ok(value),
            (Ok(_), Err(error)) => Err(error),
            (Err(error), _) => Err(error),
        }
    }

    // ---- reads ----

    pub fn library(&self, id: &str, writable: bool) -> Result<&LibraryConfig> {
        let library = self
            .shared
            .libraries
            .iter()
            .find(|library| library.id == id)
            .ok_or_else(|| Error::new(ErrorKind::NotFound).with_message("library not found"))?;
        if writable && library.readonly {
            return Err(Error::new(ErrorKind::ReadOnly).with_message("library is readonly"));
        }
        Ok(library)
    }

    /// Checks the path of an entry that is to be written: the Library is writable, the path is below the root,
    /// and every parent is an existing folder. Returns the physical path.
    pub async fn destination(&self, id: &str, relative: &str) -> Result<NestedPathBuf> {
        let (path, missing) = self.inspect_destination(id, relative).await?;
        if !missing.is_empty() {
            return Err(Error::new(ErrorKind::NotFound).with_message("parent folder not found"));
        }
        Self::nested(&path)
    }

    /// The physical path of a destination and the parents that do not exist yet, outermost first.
    async fn inspect_destination(&self, id: &str, relative: &str) -> Result<(std::path::PathBuf, Vec<std::path::PathBuf>)> {
        let library = self.library(id, true)?;
        let relative = LibraryRelativePath::parse(relative)?;
        if relative.segments().is_empty() {
            return Err(Error::new(ErrorKind::InvalidInput).with_message("cannot modify the library root"));
        }
        let mut path = library.path.clone();
        let mut missing = Vec::new();
        let last = relative.segments().len() - 1;
        for (index, segment) in relative.segments().iter().enumerate() {
            path.push(segment);
            if index == last {
                break;
            }
            // Below a parent that does not exist, nothing exists.
            if !missing.is_empty() {
                missing.push(path.clone());
                continue;
            }
            match tokio::fs::metadata(&path).await {
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => return Err(Error::new(ErrorKind::ReadOnly).with_message("cannot modify inside a file or archive")),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => missing.push(path.clone()),
                Err(error) => return Err(Self::io_error(error)),
            }
        }
        Ok((path, missing))
    }

    pub async fn source(&self, id: &str, path: &str, folder: bool, writable: bool) -> Result<ResolvedStoragePath> {
        let library = self.library(id, writable)?;
        let relative = LibraryRelativePath::parse(path)?;
        if writable && relative.segments().is_empty() {
            return Err(Error::new(ErrorKind::InvalidInput).with_message("cannot modify the library root"));
        }
        let mut resolved = self.shared.resolver.resolve_entry(&library.path, &relative).await?;
        if writable {
            if resolved.path().rank() != 0 {
                return Err(Error::new(ErrorKind::ReadOnly).with_message("archive is readonly"));
            }
            self.destination(id, path).await?;
        }
        let entry = resolved.get_entry(WorkClass::Foreground).await?;
        if folder && matches!(entry.detail, FsEntryDetail::File { archive: true }) {
            if writable {
                return Err(Error::new(ErrorKind::ReadOnly).with_message("archive is readonly"));
            }
            let mut nested = resolved.path().to_nested_path_buf();
            nested.push_archive_root().map_err(|error| Error::from_error(error, ErrorKind::InvalidInput))?;
            resolved = self.shared.storage.resolve_entry(&nested, WorkClass::Foreground).await?;
        } else if folder != matches!(entry.detail, FsEntryDetail::Dir { .. }) {
            return Err(Error::new(ErrorKind::InvalidInput).with_message("unexpected entry type"));
        }
        Ok(resolved)
    }

    pub async fn entry(&self, id: &str, path: &NestedPathBuf) -> Result<Entry> {
        let library = self.library(id, false)?;
        EntryConverter::new(&library.path).convert(&self.shared.storage.get_entry(path, WorkClass::Foreground).await?)
    }

    pub fn relative(&self, id: &str, path: &NestedPathBuf) -> Result<String> {
        let library = self.library(id, false)?;
        let local = Self::local(path)?.strip_prefix(&library.path).map_err(|_| Error::new(ErrorKind::InvalidInput))?;
        Ok(format!("/{}", local.to_string_lossy().replace('\\', "/")))
    }

    // ---- writes that need no more than one scope ----

    /// Creates the staging file of a write to `path`, which is not a visible change until it is published.
    pub async fn staging(&self, id: &str, path: &str, conflict: ConflictPolicy) -> Result<(NestedPathBuf, StagingFile)> {
        let dst = self.destination(id, path).await?;
        if conflict == ConflictPolicy::Fail && tokio::fs::symlink_metadata(Self::local(&dst)?).await.is_ok() {
            return Err(Error::new(ErrorKind::AlreadyExists).with_message("destination already exists"));
        }
        let parent = Self::local(&dst)?.parent().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
        let parent = Self::nested(parent)?;
        self.sweep_staging(&parent).await?;
        Ok((dst, self.shared.storage.create_staging(&parent).await?))
    }

    /// Removes the staging files that a stopped daemon left in `dir`.
    pub async fn sweep_staging(&self, dir: &NestedPathBuf) -> Result<u64> {
        self.shared.storage.sweep_staging(dir).await
    }

    /// Publishes a staged file at `relative` and returns the entry that now stands there.
    pub async fn publish(&self, id: &str, relative: &str, staging: StagingFile, conflict: ConflictPolicy) -> Result<Entry> {
        let dst = self.destination(id, relative).await?;
        let published = self
            .execute(&CancellationToken::new(), async |scope| scope.publish(id, Self::local(&dst)?, staging, conflict).await)
            .await?;
        match published {
            crate::service::Publish::Published { dst, .. } => self.entry(id, &Self::nested(Path::new(&dst))?).await,
            crate::service::Publish::Skipped => self.entry(id, &self.destination(id, relative).await?).await,
        }
    }

    /// Writes `bytes` to `path` in one request.
    pub async fn write(&self, id: &str, path: &str, bytes: &[u8], conflict: ConflictPolicy) -> Result<Entry> {
        let (_, mut staging) = self.staging(id, path, conflict).await?;
        staging.write_all(bytes).await?;
        self.publish(id, path, staging, conflict).await
    }

    pub async fn create_folder(&self, id: &str, path: &str, create_parents: bool) -> Result<Entry> {
        let (path, missing) = self.inspect_destination(id, path).await?;
        if !missing.is_empty() && !create_parents {
            return Err(Error::new(ErrorKind::NotFound).with_message("parent folder not found"));
        }
        let created = Self::nested(&path)?;
        self.execute(&CancellationToken::new(), async |scope| {
            for parent in &missing {
                scope.make_dir(id, parent).await?;
            }
            scope.make_dir(id, &path).await
        })
        .await?;
        self.entry(id, &created).await
    }

    // ---- conversions ----

    pub fn nested(path: &Path) -> Result<NestedPathBuf> {
        let mut nested = NestedPathBuf::new();
        nested
            .push_str(path.to_str().ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_message("path is not UTF-8"))?)
            .map_err(|error| Error::from_error(error, ErrorKind::InvalidInput))?;
        Ok(nested)
    }

    pub fn local(path: &NestedPath) -> Result<&Path> {
        if path.rank() != 0 {
            return Err(Error::new(ErrorKind::ReadOnly).with_message("archive is readonly"));
        }
        Ok(Path::new(path.iter().next().unwrap_or_default()))
    }

    pub fn io_error(error: std::io::Error) -> Error {
        let kind = match error.kind() {
            std::io::ErrorKind::NotFound => ErrorKind::NotFound,
            std::io::ErrorKind::AlreadyExists => ErrorKind::AlreadyExists,
            _ => ErrorKind::IoError,
        };
        Error::from_error(error, kind).with_message("filesystem operation failed")
    }
}

/// The scope of one operation. Every visible change to the tree goes through it, and each commit is recorded as a [`LibraryChange`](crate::service::library::mutation::LibraryChange).
#[derive(Clone)]
pub(crate) struct LibraryMutation {
    shared: Arc<Shared>,
    /// Keeps the operation open until the commits it started have ended.
    operation: SharedOperation,
    cancel: CancellationToken,
}

impl LibraryMutation {
    /// Fails when the operation was cancelled, so that the next commit does not start.
    pub fn check_cancelled(&self) -> Result<()> {
        if self.cancel.is_cancelled() {
            return Err(Error::new(ErrorKind::Cancelled));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, pin::pin, sync::Arc, time::Duration};

    use crate::service::{ArchiveRuntime, ConflictPolicy, LocalStorageDriver, Publish, StorageService, WorkBudget};
    use omnius_core_base::{
        clock::ClockUtc,
        tsid::{TsidProvider, TsidProviderImpl},
    };
    use rand::{SeedableRng as _, rngs::ChaCha20Rng};
    use testresult::TestResult;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::{
        service::library::LibraryConfig,
        service::library::mutation::{LibraryChange, LibraryChangeObserver, NewFolder},
    };

    const LIBRARY: &str = "test";
    /// Turns a wait that would never end into a failure of the test.
    const HANG: Duration = Duration::from_secs(30);

    /// Keeps what the dispatcher delivers, as short descriptions in the order of delivery.
    struct Recorder {
        changes: Arc<Mutex<Vec<String>>>,
        completed: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Recorder {
        fn describe(change: &LibraryChange) -> String {
            let path = |at: &crate::service::library::mutation::ChangeEndpoint| at.requested().path.clone();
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
            )?;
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

        fn staging_files(&self, relative: &str) -> usize {
            std::fs::read_dir(self.path(relative))
                .map(|entries| entries.flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with(".pxna-tmp-")).count())
                .unwrap_or(0)
        }

        async fn run<T, F>(&self, work: F) -> Result<T>
        where
            F: AsyncFnOnce(&LibraryMutation) -> Result<T>,
        {
            tokio::time::timeout(HANG, self.service.execute(&CancellationToken::new(), work))
                .await
                .expect("the operation ends")
        }
    }

    #[tokio::test]
    async fn a_destination_outside_the_library_is_refused() -> TestResult {
        let fixture = Fixture::new().await?;
        let error = fixture.service.destination(LIBRARY, "/../changed.txt").await.expect_err("outside the library");
        assert_eq!(*error.kind(), ErrorKind::InvalidInput);
        Ok(())
    }

    /// The owner may link to a folder elsewhere, and writes through the link reach it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_write_goes_through_a_linked_folder() -> TestResult {
        let fixture = Fixture::new().await?;
        let outside = tempfile::tempdir()?;
        std::os::unix::fs::symlink(outside.path(), fixture.path("outside"))?;
        fixture.service.write(LIBRARY, "/outside/changed.txt", b"owner link", ConflictPolicy::Fail).await?;
        assert_eq!(std::fs::read(outside.path().join("changed.txt"))?, b"owner link");
        Ok(())
    }

    #[tokio::test]
    async fn mutation_scope_records_each_commit_once_and_in_order() -> TestResult {
        let fixture = Fixture::new().await?;
        let fixture = &fixture;
        fixture
            .run(async move |scope| {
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
    async fn mutation_scope_tells_a_creation_a_replacement_and_a_conflict_name_apart() -> TestResult {
        let fixture = Fixture::new().await?;
        let fixture = &fixture;
        std::fs::write(fixture.path("old.txt"), b"old")?;
        let (vacant, replaced, aliased) = (
            fixture.staged("new.txt", b"1").await?,
            fixture.staged("old.txt", b"2").await?,
            fixture.staged("old.txt", b"3").await?,
        );
        let published = fixture
            .run(async move |scope| {
                let a = scope.publish(LIBRARY, &fixture.path("new.txt"), vacant, ConflictPolicy::Overwrite).await?;
                let b = scope.publish(LIBRARY, &fixture.path("old.txt"), replaced, ConflictPolicy::Overwrite).await?;
                let c = scope.publish(LIBRARY, &fixture.path("old.txt"), aliased, ConflictPolicy::Rename).await?;
                scope
                    .rename(LIBRARY, &fixture.path("new.txt"), LIBRARY, &fixture.path("old.txt"), ConflictPolicy::Overwrite, false)
                    .await?;
                Ok((a, b, c))
            })
            .await?;

        assert_eq!(
            fixture.recorded(),
            [
                "FileCreated /new.txt",
                "FileModified /old.txt",
                "FileCreated /old (1).txt",
                "Moved /new.txt -> /old.txt (replaced)"
            ]
        );
        assert!(
            matches!(published.2, Publish::Published { ref dst, replaced: false } if dst.ends_with("old (1).txt")),
            "the actual name is the one recorded"
        );
        Ok(())
    }

    #[tokio::test]
    async fn creating_a_folder_with_its_parents_records_each_folder_it_makes() -> TestResult {
        let fixture = Fixture::new().await?;
        std::fs::create_dir(fixture.path("a"))?;

        tokio::time::timeout(HANG, fixture.service.create_folder(LIBRARY, "/a/b/c", true)).await??;

        assert_eq!(fixture.recorded(), ["FolderCreated /a/b", "FolderCreated /a/b/c"]);
        Ok(())
    }

    #[tokio::test]
    async fn mutation_scope_a_skip_and_a_failure_record_nothing() -> TestResult {
        let fixture = Fixture::new().await?;
        let fixture = &fixture;
        std::fs::create_dir(fixture.path("full"))?;
        std::fs::write(fixture.path("full/inside.txt"), b"x")?;
        std::fs::write(fixture.path("kept.txt"), b"kept")?;
        let skipped = fixture.staged("kept.txt", b"other").await?;
        let outcome = fixture
            .run(async move |scope| {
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
    async fn mutation_scope_a_cancelled_operation_commits_nothing_and_leaves_no_staging() -> TestResult {
        let fixture = Fixture::new().await?;
        let fixture = &fixture;
        std::fs::write(fixture.path("source.txt"), b"source")?;
        let cancel = CancellationToken::new();
        cancel.cancel();
        let source = LibraryMutationService::nested(&fixture.path("source.txt"))?;
        let outcome = fixture
            .service
            .execute(&cancel, async move |scope| {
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
    async fn mutation_scope_a_cancellation_while_a_commit_waits_stops_it() -> TestResult {
        let fixture = Fixture::new().await?;
        let dir = fixture.path("dir");
        let cancel = CancellationToken::new();
        let other_commit = fixture.service.shared.commit_lock.lock().await;
        let mut waiting = pin!(fixture.service.execute(&cancel, async |scope| scope.make_dir(LIBRARY, &dir).await));
        assert!(futures::poll!(waiting.as_mut()).is_pending(), "the commit waits for the one before it");
        cancel.cancel();
        drop(other_commit);

        let result = tokio::time::timeout(HANG, waiting).await?;
        assert_eq!(result.err().map(|error| error.kind().clone()), Some(ErrorKind::Cancelled));
        assert!(!dir.exists(), "nothing had changed when the cancellation came");
        assert!(fixture.recorded().is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn mutation_scope_a_cancellation_while_a_commit_waits_for_room_in_a_queue_stops_it() -> TestResult {
        let fixture = Fixture::new().await?;
        let fixture = &fixture;
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let outcome = fixture
            .service
            .execute(&cancel, async move |scope| {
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
    async fn mutation_scope_a_cancellation_after_the_effect_started_does_not_stop_or_unrecord_it() -> TestResult {
        let fixture = Fixture::new().await?;
        let fixture = &fixture;
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        fixture
            .service
            .execute(&cancel, async move |scope| {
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
    async fn mutation_scope_a_dropped_caller_still_records_the_commit_it_started() -> TestResult {
        let fixture = Fixture::new().await?;
        let dir = fixture.path("dir");
        let cancel = CancellationToken::new();
        let other_commit = fixture.service.shared.commit_lock.lock().await;
        {
            let mut caller = pin!(fixture.service.execute(&cancel, async |scope| scope.make_dir(LIBRARY, &dir).await));
            assert!(futures::poll!(caller.as_mut()).is_pending(), "the commit waits for the one before it");
            // The request goes away here, after it started its commit.
        }
        drop(other_commit);

        tokio::time::timeout(HANG, async {
            while fixture.completed.load(std::sync::atomic::Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await?;
        assert!(dir.is_dir());
        assert_eq!(fixture.recorded(), ["FolderCreated /dir"], "the effect is recorded exactly once");
        assert_eq!(fixture.completed.load(std::sync::atomic::Ordering::SeqCst), 1);
        Ok(())
    }

    #[tokio::test]
    async fn mutation_scope_replacing_a_folder_that_gains_an_entry_keeps_the_removals_and_the_new_entry() -> TestResult {
        let fixture = Fixture::new().await?;
        let fixture = &fixture;
        std::fs::create_dir(fixture.path("dst"))?;
        std::fs::write(fixture.path("dst/a"), b"a")?;
        std::fs::write(fixture.path("dst/b"), b"b")?;
        let replacing = {
            let (service, dst) = (fixture.service.clone(), fixture.path("dst"));
            tokio::spawn(async move { service.execute(&CancellationToken::new(), async move |scope| scope.remove_tree(LIBRARY, &dst).await).await })
        };
        // The folder was listed before its first entry went, and it is removed by a later commit than its last entry.
        // The lock is taken between those commits, so the new entry arrives while none of them runs.
        tokio::time::timeout(HANG, async {
            loop {
                let _between_commits = fixture.service.shared.commit_lock.lock().await;
                if !fixture.path("dst/a").exists() || !fixture.path("dst/b").exists() {
                    return std::fs::write(fixture.path("dst/c"), b"another operation");
                }
                tokio::task::yield_now().await;
            }
        })
        .await??;

        assert!(tokio::time::timeout(HANG, replacing).await??.is_err(), "the folder is not empty, so it is not removed");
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
    async fn mutation_scope_a_folder_that_leaves_is_one_change_and_a_merge_creates_nothing() -> TestResult {
        let fixture = Fixture::new().await?;
        let fixture = &fixture;
        std::fs::create_dir_all(fixture.path("src"))?;
        std::fs::create_dir_all(fixture.path("dst"))?;
        let outcomes = fixture
            .run(async move |scope| {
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
    async fn mutation_scope_refuses_a_write_after_shutdown_and_reports_it() -> TestResult {
        let fixture = Fixture::new().await?;
        let fixture = &fixture;
        fixture.service.shared.dispatcher.shutdown(Duration::from_secs(10)).await?;

        let refused = fixture.run(async move |scope| scope.make_dir(LIBRARY, &fixture.path("late")).await).await;
        assert!(refused.is_err());
        assert!(!fixture.path("late").exists(), "a refused operation changes nothing");
        Ok(())
    }
}
