use std::path::Path;

use omnius_pxna_engine::{
    model::NestedPath,
    service::{ConflictPolicy, Publish, StagingFile, StorageService},
};

use crate::{
    prelude::*,
    service::mutation::{LibraryChange, LibraryMutation, LibraryMutationService, scope::commit::Effect},
};

/// What a rename under the lock found.
enum Renamed {
    Done(Publish),
    /// The rename crosses filesystems, so the move continues as a staged copy.
    CrossDevice,
}

impl LibraryMutation {
    /// Publishes a staged file at `dst`, following `conflict` where something is already there.
    pub async fn publish(&self, library: &str, dst: &Path, staging: StagingFile, conflict: ConflictPolicy) -> Result<Publish> {
        let requested = self.endpoint(library, dst)?;
        let dst = dst
            .to_str()
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_message("path is not UTF-8"))?
            .to_string();
        let library = library.to_string();
        let roots = self.shared.roots.clone();
        self.commit(move |_| async move {
            let published = staging.publish(&dst, conflict).await?;
            let change = match &published {
                Publish::Published { dst, replaced } => {
                    let at = roots.endpoint(&library, Path::new(dst)).unwrap_or(requested);
                    Some(if *replaced { LibraryChange::FileModified(at) } else { LibraryChange::FileCreated(at) })
                }
                Publish::Skipped => None,
            };
            Ok(Effect { value: published, change })
        })
        .await
    }

    /// Renames or moves one entry within the volume, following `conflict` where something is already there.
    pub async fn rename(&self, from_library: &str, from: &Path, to_library: &str, to: &Path, conflict: ConflictPolicy, folder: bool) -> Result<Publish> {
        match self.rename_once(from_library, from, to_library, to, conflict, folder).await? {
            Renamed::Done(published) => Ok(published),
            Renamed::CrossDevice => Err(Error::new(ErrorKind::IoError).with_message("the source and the destination are on different filesystems")),
        }
    }

    async fn rename_once(&self, from_library: &str, from: &Path, to_library: &str, to: &Path, conflict: ConflictPolicy, folder: bool) -> Result<Renamed> {
        let source = self.endpoint(from_library, from)?;
        let requested = self.endpoint(to_library, to)?;
        let (from, to) = (LibraryMutationService::nested(from)?, LibraryMutationService::nested(to)?);
        let to_library = to_library.to_string();
        let roots = self.shared.roots.clone();
        self.commit(move |shared| async move {
            let published = match shared.storage.rename(&from, &to, conflict).await {
                Ok(published) => published,
                Err(error) if StorageService::is_cross_device(&error) => return Ok(Effect::unchanged(Renamed::CrossDevice)),
                Err(error) => return Err(error.into()),
            };
            let change = match &published {
                Publish::Published { dst, replaced } => Some(LibraryChange::Moved {
                    from: source,
                    to: roots.endpoint(&to_library, Path::new(dst)).unwrap_or(requested),
                    folder,
                    replaced: *replaced,
                }),
                Publish::Skipped => None,
            };
            Ok(Effect {
                value: Renamed::Done(published),
                change,
            })
        })
        .await
    }

    /// Copies one file, which may be inside an archive, to `dst`.
    ///
    /// The copy into a staging file next to `dst` can be cancelled. Publishing it is a commit.
    pub async fn copy_file(&self, src: &NestedPath, dst_library: &str, dst: &Path, conflict: ConflictPolicy) -> Result<Publish> {
        let nested = LibraryMutationService::nested(dst)?;
        let staging = self.prepare(async { Ok(self.shared.storage.stage_copy(src, &nested).await?) }).await?;
        self.publish(dst_library, dst, staging, conflict).await
    }

    /// Moves one file from Library `from_library` to `dst`, as a rename, or as a staged copy when the two are on different filesystems.
    ///
    /// If the destination is published but the source cannot be removed, the destination is recorded and the removal error is returned.
    pub async fn move_file(&self, from_library: &str, from: &Path, to_library: &str, to: &Path, conflict: ConflictPolicy) -> Result<Publish> {
        match self.rename_once(from_library, from, to_library, to, conflict, false).await? {
            Renamed::Done(published) => return Ok(published),
            Renamed::CrossDevice => {}
        }
        let source = self.endpoint(from_library, from)?;
        let requested = self.endpoint(to_library, to)?;
        let (nested_from, nested_to) = (LibraryMutationService::nested(from)?, LibraryMutationService::nested(to)?);
        let prepared = self.prepare(async { Ok(self.shared.storage.stage_move(&nested_from, &nested_to).await?) }).await?;
        let to_library = to_library.to_string();
        let roots = self.shared.roots.clone();
        let (published, removal) = self
            .commit(move |_| async move {
                let outcome = prepared.commit(conflict).await?;
                let (change, removal) = match (&outcome.publish, outcome.source_removal) {
                    (Publish::Published { dst, replaced }, Ok(())) => (
                        Some(LibraryChange::Moved {
                            from: source,
                            to: roots.endpoint(&to_library, Path::new(dst)).unwrap_or(requested),
                            folder: false,
                            replaced: *replaced,
                        }),
                        None,
                    ),
                    // The source stays, so the move did not happen: only a file appeared at the destination.
                    (Publish::Published { dst, replaced }, Err(error)) => {
                        let at = roots.endpoint(&to_library, Path::new(dst)).unwrap_or(requested);
                        (Some(if *replaced { LibraryChange::FileModified(at) } else { LibraryChange::FileCreated(at) }), Some(error))
                    }
                    (Publish::Skipped, _) => (None, None),
                };
                Ok(Effect {
                    value: (outcome.publish, removal),
                    change,
                })
            })
            .await?;
        match removal {
            Some(error) => Err(error.into()),
            None => Ok(published),
        }
    }
}
