use std::path::{Path, PathBuf};

use crate::core::nfs::ConflictPolicy;
use crate::{
    prelude::*,
    service::library::mutation::{LibraryChange, LibraryMutation, LibraryMutationService, scope::commit::Effect},
};

/// What `new_folder` did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NewFolder {
    /// The destination exists and the policy keeps it, so nothing was created.
    Skipped,
    /// A folder was already there and the entries go into it.
    Merged(PathBuf),
    /// A folder was created, under a different name if the policy renames.
    Created(PathBuf),
}

impl LibraryMutation {
    /// Creates one folder, without its parents.
    pub async fn make_dir(&self, library: &str, path: &Path) -> Result<()> {
        let at = self.endpoint(library, path)?;
        let nested = LibraryMutationService::nested(path)?;
        self.commit(move |shared| async move {
            shared.storage.make_dir(&nested).await?;
            Ok(Effect::changed((), LibraryChange::FolderCreated(at)))
        })
        .await
    }

    /// Creates the folder an entry is copied or moved into, following `conflict` where something is already there.
    ///
    /// A file in the way of `Overwrite` is not removed here; see `remove_file`.
    pub async fn new_folder(&self, library: &str, destination: &Path, conflict: ConflictPolicy) -> Result<NewFolder> {
        for index in 0..=10_000 {
            let candidate = if index == 0 {
                destination.to_path_buf()
            } else {
                let name = destination.file_name().and_then(|name| name.to_str()).ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
                destination.with_file_name(format!("{name} ({index})"))
            };
            let at = self.endpoint(library, &candidate)?;
            let nested = LibraryMutationService::nested(&candidate)?;
            let created = self
                .commit(move |shared| async move {
                    match shared.storage.make_dir(&nested).await {
                        Ok(()) => Ok(Effect::changed(Some(true), LibraryChange::FolderCreated(at))),
                        Err(error) if *error.kind() == crate::ErrorKind::AlreadyExists => {
                            // Whatever stands there is looked at under the lock, so the answer holds until the commit ends.
                            let is_dir = tokio::fs::symlink_metadata(LibraryMutationService::local(&nested)?).await.is_ok_and(|meta| meta.is_dir());
                            Ok(Effect::unchanged(is_dir.then_some(false)))
                        }
                        Err(error) => Err(error),
                    }
                })
                .await?;
            match (created, conflict) {
                (Some(true), _) => return Ok(NewFolder::Created(candidate)),
                (Some(false), ConflictPolicy::Overwrite) => return Ok(NewFolder::Merged(candidate)),
                (_, ConflictPolicy::Skip) => return Ok(NewFolder::Skipped),
                (_, ConflictPolicy::Rename) => continue,
                _ => return Err(Error::new(ErrorKind::AlreadyExists).with_public_message("destination already exists")),
            }
        }
        Err(Error::new(ErrorKind::LimitExceeded).with_public_message("no available destination name"))
    }

    /// Removes one file, link or archive.
    pub async fn remove_file(&self, library: &str, path: &Path) -> Result<()> {
        let at = self.endpoint(library, path)?;
        let nested = LibraryMutationService::nested(path)?;
        self.commit(move |shared| async move {
            shared.storage.remove_file(&nested).await?;
            Ok(Effect::changed((), LibraryChange::FileDeleted(at)))
        })
        .await
    }

    /// Removes one folder, which must be empty.
    pub async fn remove_dir(&self, library: &str, path: &Path) -> Result<()> {
        let at = self.endpoint(library, path)?;
        let nested = LibraryMutationService::nested(path)?;
        self.commit(move |shared| async move {
            shared.storage.remove_dir(&nested).await?;
            Ok(Effect::changed((), LibraryChange::FolderDeleted(at)))
        })
        .await
    }

    /// Removes a folder after all of it has been moved to `to`, which is recorded as the folder leaving its source.
    pub async fn leave_folder(&self, from_library: &str, from: &Path, to_library: &str, to: &Path, merged: bool) -> Result<()> {
        let source = self.endpoint(from_library, from)?;
        let destination = self.endpoint(to_library, to)?;
        let nested = LibraryMutationService::nested(from)?;
        self.commit(move |shared| async move {
            shared.storage.remove_dir(&nested).await?;
            Ok(Effect::changed(
                (),
                LibraryChange::FolderMoved {
                    from: source,
                    to: destination,
                    merged,
                },
            ))
        })
        .await
    }

    /// Removes whatever stands at `path` so that a file can take its place: a file, or a folder and everything in it.
    ///
    /// Each entry is its own commit, children before their folder, and the walk lists each folder once.
    /// It stops at the first entry that cannot be removed, which includes a folder that another operation has put something into since it was listed,
    /// and keeps every removal made until then.
    pub async fn remove_tree(&self, library: &str, path: &Path) -> Result<()> {
        let mut pending = vec![(path.to_path_buf(), false)];
        while let Some((path, listed)) = pending.pop() {
            self.check_cancelled()?;
            let meta = tokio::fs::symlink_metadata(&path).await.map_err(LibraryMutationService::io_error)?;
            if meta.is_symlink() {
                return Err(Error::new(ErrorKind::ReadOnly).with_public_message("cannot overwrite a symbolic link"));
            }
            if !meta.is_dir() {
                self.remove_file(library, &path).await?;
            } else if listed {
                self.remove_dir(library, &path).await?;
            } else {
                // The folder comes back after its children, which are removed first.
                pending.push((path.clone(), true));
                let mut entries = tokio::fs::read_dir(&path).await.map_err(LibraryMutationService::io_error)?;
                while let Some(entry) = entries.next_entry().await.map_err(LibraryMutationService::io_error)? {
                    pending.push((entry.path(), false));
                }
            }
        }
        Ok(())
    }
}
