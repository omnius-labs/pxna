use futures::{FutureExt as _, future::BoxFuture};
use std::{
    io,
    panic::AssertUnwindSafe,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio_util::sync::CancellationToken;

use omnius_pxna_engine::{
    model::{FsEntryDetail, FsEntryKind, NestedPathBuf},
    service::{ConflictPolicy, MoveOutcome, Publish, RatingTagService, ResolvedStoragePath, ShelfService, StagingFile, StorageService, WorkClass},
};
use omnius_pxna_interface::models;

use crate::{
    config::LibraryConfig,
    prelude::*,
    service::{
        library::{EntryConverter, LibraryPathResolver, LibraryRelativePath},
        listing::{ListingInvalidation, ListingSnapshots},
        timeline::TimelineService,
    },
};

mod adapter;
mod endpoint;
#[cfg(test)]
mod tests;
mod transfer;

use adapter::{Effect, Reactions};
pub(super) use endpoint::Source;
use endpoint::Target;
use endpoint::{Directory, Identity, Root};
pub(super) use transfer::Destination;

/// Resolves Library paths and owns the shared commit lock for every scope.
pub struct LibraryMutationService {
    libraries: Vec<LibraryConfig>,
    storage: Arc<StorageService>,
    commit: Arc<TokioMutex<()>>,
    #[cfg(test)]
    pub(super) copy_prepared: tokio::sync::Notify,
    #[cfg(test)]
    probe: tests::Probe,
    resolver: LibraryPathResolver,
    snapshots: Arc<ListingSnapshots>,
    timeline: Arc<TimelineService>,
    rating_tags: Arc<RatingTagService>,
    shelves: Arc<ShelfService>,
}

impl LibraryMutationService {
    pub fn new(
        libraries: &[LibraryConfig],
        storage: Arc<StorageService>,
        max_depth: usize,
        snapshots: Arc<ListingSnapshots>,
        timeline: Arc<TimelineService>,
        rating_tags: Arc<RatingTagService>,
        shelves: Arc<ShelfService>,
    ) -> Self {
        Self {
            libraries: libraries.to_vec(),
            resolver: LibraryPathResolver::new(storage.clone(), max_depth),
            storage,
            commit: Arc::new(TokioMutex::new(())),
            #[cfg(test)]
            copy_prepared: tokio::sync::Notify::new(),
            #[cfg(test)]
            probe: tests::Probe::default(),
            snapshots,
            timeline,
            rating_tags,
            shelves,
        }
    }

    pub(super) fn library(&self, id: &str, writable: bool) -> Result<&LibraryConfig> {
        let library = self
            .libraries
            .iter()
            .find(|library| library.id == id)
            .ok_or_else(|| Error::new(ErrorKind::NotFound).with_message("library not found"))?;
        if writable && library.readonly {
            return Err(Error::new(ErrorKind::ReadOnly).with_message("library is readonly"));
        }
        Ok(library)
    }

    /// 入力の相対 path と親を検査し、archive 内の変更を拒否する。
    pub(crate) async fn destination(&self, id: &str, relative: &str) -> Result<NestedPathBuf> {
        let library = self.library(id, true)?;
        let relative = LibraryRelativePath::parse(relative)?;
        if relative.segments().is_empty() {
            return Err(Error::new(ErrorKind::InvalidInput).with_message("cannot modify the library root"));
        }
        let mut path = library.path.clone();
        let last = relative.segments().len() - 1;
        for (index, segment) in relative.segments().iter().enumerate() {
            path.push(segment);
            if index == last {
                break;
            }
            match tokio::fs::metadata(&path).await {
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => return Err(Error::new(ErrorKind::ReadOnly).with_message("cannot modify inside a file or archive")),
                Err(error) => return Err(Self::io_error(error)),
            }
        }
        Self::nested(&path)
    }

    pub async fn source(&self, id: &str, path: &str, folder: bool, writable: bool) -> Result<ResolvedStoragePath> {
        let library = self.library(id, writable)?;
        let relative = LibraryRelativePath::parse(path)?;
        if writable && relative.segments().is_empty() {
            return Err(Error::new(ErrorKind::InvalidInput).with_message("cannot modify the library root"));
        }
        let mut resolved = self.resolver.resolve_entry(&library.path, &relative).await?;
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
            resolved = self.storage.resolve_entry(&nested, WorkClass::Foreground).await?;
        } else if folder != matches!(entry.detail, FsEntryDetail::Dir { .. }) {
            return Err(Error::new(ErrorKind::InvalidInput).with_message("unexpected entry type"));
        }
        Ok(resolved)
    }

    pub(super) async fn entry(&self, id: &str, path: &NestedPathBuf) -> Result<models::FileSystemEntry> {
        let library = self.library(id, false)?;
        EntryConverter::new(&library.path).convert(&self.storage.get_entry(path, WorkClass::Foreground).await?)
    }

    fn relative(&self, id: &str, path: &NestedPathBuf) -> Result<String> {
        let library = self.library(id, false)?;
        let local = Self::local(path)?.strip_prefix(&library.path).map_err(|_| Error::new(ErrorKind::InvalidInput))?;
        Ok(format!("/{}", local.to_string_lossy().replace('\\', "/")))
    }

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

    pub(super) fn nested(path: &Path) -> Result<NestedPathBuf> {
        let mut nested = NestedPathBuf::new();
        nested
            .push_str(path.to_str().ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_message("path is not UTF-8"))?)
            .map_err(|error| Error::from_error(error, ErrorKind::InvalidInput))?;
        Ok(nested)
    }

    fn local(path: &NestedPathBuf) -> Result<&Path> {
        if path.rank() != 0 {
            return Err(Error::new(ErrorKind::ReadOnly).with_message("archive is readonly"));
        }
        Ok(Path::new(path.iter().next().unwrap_or_default()))
    }

    pub(super) fn io_error(error: io::Error) -> Error {
        let kind = match error.kind() {
            io::ErrorKind::NotFound => ErrorKind::NotFound,
            io::ErrorKind::AlreadyExists => ErrorKind::AlreadyExists,
            _ => ErrorKind::IoError,
        };
        Error::from_error(error, kind).with_message("filesystem operation failed")
    }
}

/// A session can append bytes, but only a mutation can publish them.
pub(super) struct UploadStaging {
    dst: Target,
    staging: StagingFile,
    conflict: ConflictPolicy,
}

impl UploadStaging {
    #[cfg(test)]
    pub(super) fn path(&self) -> &Path {
        self.staging.path()
    }
    pub(super) async fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        Ok(self.staging.write_all(bytes).await?)
    }
}

pub(super) struct LibraryMutation {
    service: Arc<LibraryMutationService>,
    cancel: CancellationToken,
    roots: Vec<Root>,
    reactions: Reactions,
}

impl LibraryMutationService {
    /// The spawned task owns both the admitted commit and the single completion path.
    pub(super) async fn execute<T: Send + 'static>(
        self: &Arc<Self>,
        cancel: CancellationToken,
        action: impl for<'a> FnOnce(&'a mut LibraryMutation) -> BoxFuture<'a, Result<T>> + Send + 'static,
    ) -> Result<T> {
        let service = self.clone();
        let disconnect = cancel.clone().drop_guard();
        let result = tokio::spawn(async move {
            let roots = Root::resolve(&service.libraries).await;
            let mut scope = LibraryMutation {
                service: service.clone(),
                cancel,
                roots,
                reactions: Reactions::default(),
            };
            let result = AssertUnwindSafe(async { action(&mut scope).await }).catch_unwind().await;
            #[cfg(test)]
            let effects = scope.reactions.effects.clone();
            scope.reactions.complete(&service).await;
            #[cfg(test)]
            service.probe.completed.lock().push(effects);
            match result {
                Ok(result) => result,
                Err(panic) => std::panic::resume_unwind(panic),
            }
        })
        .await;
        disconnect.disarm();
        result.map_err(Self::task_error)?
    }

    pub(super) fn task_error(error: tokio::task::JoinError) -> Error {
        Error::from_error(error, ErrorKind::TaskError)
    }

    pub(super) async fn target(&self, id: &str, path: &str) -> Result<Target> {
        let dst = self.destination(id, path).await?;
        Target::new(self.library(id, true)?, Self::local(&dst)?).await
    }

    pub(super) async fn select(&self, id: &str, path: &str, folder: bool, writable: bool) -> Result<Source> {
        let resolved = self.source(id, path, folder, writable).await?;
        Source::open(self.library(id, writable)?, resolved).await
    }

    pub async fn create_folder(self: &Arc<Self>, id: &str, body: &models::CreateFolderRequest) -> Result<models::FileSystemEntry> {
        let (id, path, parents) = (id.to_owned(), body.path.clone(), body.create_parents.unwrap_or(false));
        self.execute(CancellationToken::new(), move |scope| {
            Box::pin(async move {
                let dst = scope.create_folder(&id, &path, parents).await?;
                scope.service.entry(&id, &dst).await
            })
        })
        .await
    }

    pub(super) async fn staging(&self, id: &str, path: &str, conflict: ConflictPolicy) -> Result<(String, UploadStaging)> {
        let dst = self.target(id, path).await?;
        if conflict == ConflictPolicy::Fail && tokio::fs::symlink_metadata(&dst.path).await.is_ok() {
            return Err(Error::new(ErrorKind::AlreadyExists).with_message("destination already exists"));
        }
        let parent = Self::nested(dst.path.parent().unwrap())?;
        self.storage.sweep_staging(&parent).await?;
        let staging = self.storage.create_staging(&parent).await?;
        Ok((self.relative(id, &dst.nested()?)?, UploadStaging { dst, staging, conflict }))
    }

    pub async fn write(self: &Arc<Self>, id: &str, path: &str, bytes: &[u8], conflict: ConflictPolicy) -> Result<models::FileSystemEntry> {
        let (_, mut staging) = self.staging(id, path, conflict).await?;
        staging.write_all(bytes).await?;
        self.commit_write(staging, || {}).await
    }

    pub(super) async fn commit_write(self: &Arc<Self>, staging: UploadStaging, committed: impl FnOnce() + Send + 'static) -> Result<models::FileSystemEntry> {
        let id = staging.dst.library.clone();
        let dst = self
            .execute(CancellationToken::new(), move |scope| {
                Box::pin(async move {
                    let path = scope.write(staging).await?;
                    committed();
                    Ok(path)
                })
            })
            .await?;
        self.entry(&id, &dst).await
    }

    #[cfg(test)]
    pub async fn delete(self: &Arc<Self>, id: &str, path: &str, folder: bool) -> Result<()> {
        let src = self.select(id, path, folder, true).await?;
        self.execute(CancellationToken::new(), move |scope| Box::pin(async move { scope.remove(&src).await })).await
    }

    #[cfg(test)]
    pub(super) async fn hold_commit(&self) -> tokio::sync::OwnedMutexGuard<()> {
        self.commit.clone().lock_owned().await
    }
}

enum FolderOrigin<'a> {
    Direct,
    Copy(&'a Source),
    Move(&'a Source),
}

impl LibraryMutation {
    fn check_cancel(&self) -> Result<()> {
        if self.cancel.is_cancelled() {
            return Err(Error::new(ErrorKind::Cancelled));
        }
        Ok(())
    }

    async fn prepare<T>(&self, work: impl Future<Output = T>) -> Result<T> {
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(Error::new(ErrorKind::Cancelled)),
            result = work => Ok(result),
        }
    }

    async fn admit(&self) -> Result<tokio::sync::OwnedMutexGuard<()>> {
        self.prepare(self.service.commit.clone().lock_owned()).await
    }

    async fn write(&mut self, upload: UploadStaging) -> Result<NestedPathBuf> {
        let UploadStaging { dst, staging, conflict } = upload;
        let nested = dst.nested()?;
        let publication = self.prepare(staging.prepare(nested.as_str(), conflict)).await??;
        let _guard = self.admit().await?;
        dst.check().await?;
        self.check_cancel()?;
        #[cfg(test)]
        self.service.probe.pause("admitted", &dst.path).await;
        let outcome = publication.publish().await?;
        Ok(self.record_publication(None, &dst, MoveOutcome::Finished(outcome))?.unwrap_or(nested))
    }

    async fn create_folder(&mut self, id: &str, path: &str, parents: bool) -> Result<NestedPathBuf> {
        let relative = LibraryRelativePath::parse(path)?;
        let (name, ancestors) = relative.segments().split_last().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
        let library = self.service.library(id, true)?.clone();
        let mut current = library.path.clone();
        let mut parent: Option<Directory> = None;
        for part in ancestors {
            current.push(part);
            let target = match parent {
                Some(dir) => dir.child(part)?,
                None => Target::new(&library, &current).await?,
            };
            parent = Some(match Identity::read(&current).await {
                Ok(identity) if identity.folder => target.directory(identity)?,
                Ok(identity) if identity.link => {
                    // Configured libraries may allow a directory reached through a link.
                    target.check().await?;
                    identity.check().await?;
                    if !tokio::fs::metadata(&current).await.map_err(LibraryMutationService::io_error)?.is_dir() {
                        return Err(Error::new(ErrorKind::ReadOnly));
                    }
                    parent = None;
                    continue;
                }
                Ok(_) => return Err(Error::new(ErrorKind::ReadOnly)),
                Err(error) if parents && *error.kind() == ErrorKind::NotFound => self.create_directory(&target, FolderOrigin::Direct).await?,
                Err(error) => return Err(error),
            });
        }
        let target = match parent {
            Some(dir) => dir.child(name)?,
            None => Target::new(&library, &current.join(name)).await?,
        };
        self.create_directory(&target, FolderOrigin::Direct).await?;
        target.nested()
    }

    async fn create_directory(&mut self, target: &Target, origin: FolderOrigin<'_>) -> Result<Directory> {
        let nested = target.nested()?;
        #[cfg(test)]
        self.service.probe.pause("create", &target.path).await;
        let _guard = self.admit().await?;
        target.check().await?;
        if let FolderOrigin::Copy(source) | FolderOrigin::Move(source) = origin {
            source.check().await?;
        }
        self.check_cancel()?;
        self.service.storage.make_dir(&nested).await?;
        self.reactions.effects.push(Effect::Created {
            dst: target.endpoint(&self.roots, &target.path, true),
            for_move: matches!(origin, FolderOrigin::Move(_)),
        });
        target.directory(Identity::read(&target.path).await?)
    }

    pub(super) async fn remove(&mut self, source: &Source) -> Result<()> {
        let (target, identity) = source.writable()?;
        self.unlink(target, identity, None, None).await
    }

    async fn unlink(&mut self, target: &Target, identity: &Identity, moved: Option<(&Directory, bool)>, replacing: Option<&Source>) -> Result<()> {
        self.service.library(&target.library, true)?;
        let path = target.nested()?;
        #[cfg(test)]
        self.service.probe.pause("remove", &target.path).await;
        let _guard = self.admit().await?;
        target.check().await?;
        identity.check().await?;
        if let Some(source) = replacing {
            source.check().await?;
        }
        if let Some((dir, _)) = moved {
            dir.check().await?;
        }
        let src = target.endpoint(&self.roots, &target.path, identity.folder);
        self.check_cancel()?;
        if identity.folder {
            self.service.storage.remove_dir(&path).await?;
        } else {
            self.service.storage.remove_file(&path).await?;
        }
        let effect = match moved {
            Some((dir, merged)) => Effect::FolderLeft {
                src,
                dst: dir.target.endpoint(&self.roots, &dir.target.path, false),
                merged,
            },
            None => Effect::Removed { src, kind: identity.kind() },
        };
        self.reactions.effects.push(effect);
        Ok(())
    }
}
