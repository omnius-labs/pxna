use super::*;
use omnius_pxna_engine::{model::NestedPath, service::MoveAttempt};

impl LibraryMutation {
    pub(in super::super) async fn directory(&mut self, source: &Source, destination: &Destination, moving: bool, conflict: ConflictPolicy) -> Result<Option<(Directory, bool)>> {
        source.check().await?;
        let target = &destination.target;
        if let Some(existing) = &destination.selected {
            match conflict {
                ConflictPolicy::Fail => return Err(Error::new(ErrorKind::AlreadyExists)),
                ConflictPolicy::Skip => return Ok(None),
                ConflictPolicy::Overwrite if existing.folder => {
                    let directory = target.directory(existing.clone())?;
                    directory.check().await?;
                    return Ok(Some((directory, true)));
                }
                ConflictPolicy::Overwrite => self.remove_conflict(source, target, existing).await?,
                ConflictPolicy::Rename => {}
            }
        }
        for index in 0..=10_000 {
            let candidate = if index == 0 {
                target.clone()
            } else {
                let name = target.path.file_name().and_then(|name| name.to_str()).ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
                target.named(&format!("{name} ({index})"))
            };
            let origin = if moving { FolderOrigin::Move(source) } else { FolderOrigin::Copy(source) };
            match self.create_directory(&candidate, origin).await {
                Ok(directory) => return Ok(Some((directory, false))),
                Err(error) if *error.kind() == ErrorKind::AlreadyExists && conflict == ConflictPolicy::Rename => {}
                Err(error) => return Err(error),
            }
        }
        Err(Error::new(ErrorKind::LimitExceeded).with_message("no available destination name"))
    }

    pub(in super::super) async fn leave_folder(&mut self, source: &Source, dst: &Directory, merged: bool) -> Result<()> {
        let (target, identity) = source.writable()?;
        self.unlink(target, identity, Some((dst, merged)), None).await
    }

    /// Snapshot the candidates before the first removal in each directory.
    /// Reopening the directory to drain it would also consume concurrent arrivals.
    fn remove_conflict<'a>(&'a mut self, source: &'a Source, target: &'a Target, selected: &'a Identity) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.check_cancel()?;
            if selected.link {
                return Err(Error::new(ErrorKind::ReadOnly).with_message("cannot overwrite a symbolic link"));
            }
            if selected.folder {
                let directory = target.directory(selected.clone())?;
                directory.check().await?;
                let mut entries = tokio::fs::read_dir(&target.path).await.map_err(LibraryMutationService::io_error)?;
                let mut children = Vec::new();
                while let Some(entry) = entries.next_entry().await.map_err(LibraryMutationService::io_error)? {
                    self.check_cancel()?;
                    let name = entry.file_name();
                    let child = directory.child(name.to_str().ok_or_else(|| Error::new(ErrorKind::InvalidInput))?)?;
                    let identity = Identity::read(&child.path).await?;
                    children.push((child, identity));
                }
                for (child, identity) in children {
                    self.remove_conflict(source, &child, &identity).await?;
                }
            }
            self.unlink(target, selected, None, Some(source)).await
        })
    }

    pub(in super::super) async fn transfer(&mut self, source: &Source, destination: &Destination, moving: bool, mut conflict: ConflictPolicy) -> Result<Option<NestedPathBuf>> {
        let target = &destination.target;
        let src = source.resolved.path();
        let dst = target.nested()?;
        if conflict == ConflictPolicy::Overwrite
            && let Some(existing) = &destination.selected
        {
            let folder = source.local.as_ref().is_some_and(|(_, identity)| identity.folder);
            if existing.folder || folder {
                if existing.folder && folder {
                    return Err(Error::new(ErrorKind::AlreadyExists));
                }
                self.remove_conflict(source, target, existing).await?;
                #[cfg(test)]
                self.service.probe.pause("vacant", &target.path).await;
                conflict = ConflictPolicy::Fail;
            }
        }
        if !moving {
            let prepared = self.prepare(self.service.storage.prepare_copy(src, &dst, conflict)).await??;
            #[cfg(test)]
            self.service.copy_prepared.notify_one();
            let _guard = self.admit_transfer(source, target).await?;
            return self.record_publication(None, target, MoveOutcome::Finished(prepared.publish().await?));
        }

        let (from, identity) = source.writable()?;
        self.service.library(&from.library, true)?;
        let guard = self.admit_transfer(source, target).await?;
        let origin = Some((from, identity.kind()));
        if from.library == target.library {
            let published = self.service.storage.rename(src, &dst, conflict).await?;
            return self.record_publication(origin, target, MoveOutcome::Finished(published));
        }
        let storage = self.service.storage.clone();
        match storage.try_move_file(src, &dst, conflict).await? {
            MoveAttempt::Finished(result) => self.record_publication(origin, target, MoveOutcome::Finished(result)),
            MoveAttempt::CrossDevice(fallback) => {
                drop(guard);
                let prepared = self.prepare(fallback.prepare()).await??;
                let _guard = self.admit_transfer(source, target).await?;
                self.record_publication(origin, target, prepared.commit().await?)
            }
        }
    }

    async fn admit_transfer(&self, source: &Source, target: &Target) -> Result<tokio::sync::OwnedMutexGuard<()>> {
        let guard = self.admit().await?;
        source.check().await?;
        target.check().await?;
        self.check_cancel()?;
        Ok(guard)
    }

    pub(in super::super) async fn sweep(&self, parent: &NestedPath) -> Result<()> {
        self.service.storage.sweep_staging(parent).await?;
        Ok(())
    }

    pub(super) fn record_publication(&mut self, origin: Option<(&Target, FsEntryKind)>, target: &Target, outcome: MoveOutcome) -> Result<Option<NestedPathBuf>> {
        let (actual, replaced, error) = match outcome {
            MoveOutcome::Finished(Publish::Skipped) => return Ok(None),
            MoveOutcome::Finished(Publish::Published { dst, replaced }) => (dst, replaced, None),
            MoveOutcome::SourceRetained { dst, replaced, error } => (dst, replaced, Some(error)),
        };
        let path = Path::new(&actual);
        let folder = origin.as_ref().is_some_and(|(_, kind)| *kind == FsEntryKind::Dir);
        let dst = target.endpoint(&self.roots, path, folder);
        let effect = match origin {
            Some((source, kind)) if error.is_none() => Effect::Moved {
                src: source.endpoint(&self.roots, &source.path, folder),
                dst,
                kind,
                replaced,
            },
            _ => Effect::Published { dst, replaced },
        };
        self.reactions.effects.push(effect);
        if let Some(error) = error {
            return Err(error.into());
        }
        Ok(Some(LibraryMutationService::nested(path)?))
    }
}

/// Keep the conflict candidate selected by the walk. Never start a second walk
/// against a different tree if the name was reused while waiting for a permit.
pub(crate) struct Destination {
    target: Target,
    selected: Option<Identity>,
}

impl Destination {
    pub(crate) fn path(&self) -> &Path {
        &self.target.path
    }

    pub(crate) fn is_directory(&self) -> bool {
        self.selected.as_ref().is_some_and(|entry| entry.folder)
    }
}

impl Target {
    pub(crate) async fn inspect(self) -> Result<Destination> {
        let selected = match Identity::read(&self.path).await {
            Ok(identity) => Some(identity),
            Err(error) if *error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        Ok(Destination { target: self, selected })
    }
}
