//! The scope through which the daemon changes the tree under a Library, and the service that opens it
//! (Library Mutation Design §2).

use std::{future::Future, path::Path, sync::Arc};

use omnius_pxna_engine::{
    model::{FsEntryDetail, NestedPath, NestedPathBuf},
    service::{ConflictPolicy, ResolvedStoragePath, StagingFile, StorageService, WorkClass},
};
use omnius_pxna_interface::models;
use tokio_util::sync::CancellationToken;

use crate::{
    config::LibraryConfig,
    prelude::*,
    service::{
        library::{EntryConverter, LibraryPathResolver, LibraryRelativePath},
        mutation::{LibraryChangeDispatcher, LibraryRoots, SharedOperation},
    },
};

mod commit;
mod files;
mod folders;

pub use folders::NewFolder;

#[cfg(test)]
mod tests;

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
    /// Stops the next commit under the lock, so that a test can act while one is in flight.
    #[cfg(test)]
    gate: Mutex<Option<Arc<CommitGate>>>,
}

/// Where the next commit stops: `reached` is told when it holds the lock, and it goes on when a permit is added to `release`.
#[cfg(test)]
pub(super) struct CommitGate {
    pub reached: tokio::sync::Notify,
    pub release: tokio::sync::Semaphore,
}

/// Opens a [`LibraryMutation`] for each operation and answers the questions that need no scope.
#[derive(Clone)]
pub struct LibraryMutationService {
    shared: Arc<Shared>,
}

impl LibraryMutationService {
    pub fn new(libraries: &[LibraryConfig], storage: Arc<StorageService>, max_depth: usize, dispatcher: Arc<LibraryChangeDispatcher>) -> Self {
        Self {
            shared: Arc::new(Shared {
                libraries: libraries.to_vec(),
                roots: LibraryRoots::new(libraries),
                resolver: LibraryPathResolver::new(storage.clone(), max_depth),
                storage,
                dispatcher,
                commit_lock: TokioMutex::new(()),
                #[cfg(test)]
                gate: Mutex::new(None),
            }),
        }
    }

    /// Runs `work` with the scope of one operation, and returns after every observer has applied what the operation committed.
    ///
    /// The scope records each commit as it happens, so a failure or a cancellation of `work` keeps the changes made until then.
    /// Cancelling `cancel` stops the preparation of the next commit, but never one that has started.
    /// If the caller drops the future, started commits still finish and the operation still completes.
    pub async fn execute<T, F, Fut>(&self, cancel: &CancellationToken, work: F) -> Result<T>
    where
        F: FnOnce(LibraryMutation) -> Fut,
        Fut: Future<Output = Result<T>>,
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
        let result = work(scope).await;
        // A change that could not be applied must not be acknowledged, even if `work` did not fail.
        let applied = operation.finish().await;
        match (result, applied) {
            (Ok(value), Ok(())) => Ok(value),
            (Ok(_), Err(error)) => Err(error),
            (Err(error), _) => Err(error),
        }
    }

    /// Returns once no commit holds the lock, so that the change of every effect that has happened is in the observer queues.
    #[cfg(test)]
    pub async fn wait_for_commits(&self) {
        drop(self.shared.commit_lock.lock().await);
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

    pub async fn entry(&self, id: &str, path: &NestedPathBuf) -> Result<models::FileSystemEntry> {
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
        Ok(self.shared.storage.sweep_staging(dir).await?)
    }

    /// Publishes a staged file at `relative` and returns the entry that now stands there.
    pub async fn publish(&self, id: &str, relative: &str, staging: StagingFile, conflict: ConflictPolicy) -> Result<models::FileSystemEntry> {
        let dst = self.destination(id, relative).await?;
        let published = self
            .execute(
                &CancellationToken::new(),
                |scope| async move { scope.publish(id, Self::local(&dst)?, staging, conflict).await },
            )
            .await?;
        match published {
            omnius_pxna_engine::service::Publish::Published { dst, .. } => self.entry(id, &Self::nested(Path::new(&dst))?).await,
            omnius_pxna_engine::service::Publish::Skipped => self.entry(id, &self.destination(id, relative).await?).await,
        }
    }

    /// Writes `bytes` to `path` in one request.
    pub async fn write(&self, id: &str, path: &str, bytes: &[u8], conflict: ConflictPolicy) -> Result<models::FileSystemEntry> {
        let (_, mut staging) = self.staging(id, path, conflict).await?;
        staging.write_all(bytes).await?;
        self.publish(id, path, staging, conflict).await
    }

    pub async fn create_folder(&self, id: &str, body: &models::CreateFolderRequest) -> Result<models::FileSystemEntry> {
        let (path, missing) = self.inspect_destination(id, &body.path).await?;
        if !missing.is_empty() && !body.create_parents.unwrap_or(false) {
            return Err(Error::new(ErrorKind::NotFound).with_message("parent folder not found"));
        }
        let created = Self::nested(&path)?;
        self.execute(&CancellationToken::new(), |scope| async move {
            for parent in &missing {
                scope.make_dir(id, parent).await?;
            }
            scope.make_dir(id, &path).await
        })
        .await?;
        self.entry(id, &created).await
    }

    // ---- conversions ----

    pub fn conflict(policy: Option<models::ConflictPolicy>) -> ConflictPolicy {
        match policy.unwrap_or(models::ConflictPolicy::Fail) {
            models::ConflictPolicy::Fail => ConflictPolicy::Fail,
            models::ConflictPolicy::Skip => ConflictPolicy::Skip,
            models::ConflictPolicy::Overwrite => ConflictPolicy::Overwrite,
            models::ConflictPolicy::Rename => ConflictPolicy::Rename,
        }
    }

    /// The policy of a write to an exact path, which has no `rename`.
    pub fn write_conflict(policy: Option<models::WriteConflictPolicy>) -> ConflictPolicy {
        match policy.unwrap_or(models::WriteConflictPolicy::Fail) {
            models::WriteConflictPolicy::Fail => ConflictPolicy::Fail,
            models::WriteConflictPolicy::Skip => ConflictPolicy::Skip,
            models::WriteConflictPolicy::Overwrite => ConflictPolicy::Overwrite,
        }
    }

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

/// The scope of one operation. Every visible change to the tree goes through it, and each commit is recorded as a [`LibraryChange`](crate::service::mutation::LibraryChange).
#[derive(Clone)]
pub struct LibraryMutation {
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
