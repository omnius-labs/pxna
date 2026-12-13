use std::{fs::Metadata, sync::Arc};

use super::{ConflictPolicy, PreparedPublication, Publish, StorageService};
use crate::{
    core::nfs::{FileStorageDriver, FileStorageLocal, is_cross_device},
    model::{FsEntryKind, NestedPath},
    prelude::*,
};

/// An unsuccessful cross-device rename has no visible effect. Release the
/// commit lock before preparing the fallback.
pub enum MoveAttempt<'a> {
    Finished(Publish),
    CrossDevice(CrossDeviceMove<'a>),
}

pub struct CrossDeviceMove<'a> {
    storage: &'a StorageService,
    src: &'a NestedPath,
    dst: &'a NestedPath,
    conflict: ConflictPolicy,
    before: Metadata,
}

impl StorageService {
    pub async fn try_move_file<'a>(&'a self, src: &'a NestedPath, dst: &'a NestedPath, conflict: ConflictPolicy) -> Result<MoveAttempt<'a>> {
        match self.rename(src, dst, conflict).await {
            Ok(result) => Ok(MoveAttempt::Finished(result)),
            Err(error) if is_cross_device(&error) => Ok(MoveAttempt::CrossDevice(CrossDeviceMove {
                before: tokio::fs::symlink_metadata(src.as_str()).await?,
                storage: self,
                src,
                dst,
                conflict,
            })),
            Err(error) => Err(error),
        }
    }
}

impl CrossDeviceMove<'_> {
    pub async fn prepare(self) -> Result<PreparedMove> {
        let publication = self.storage.prepare_copy(self.src, self.dst, self.conflict).await?;
        Ok(PreparedMove {
            publication,
            driver: self.storage.local.clone(),
            src: self.src.as_str().to_owned(),
            before: self.before,
        })
    }
}

pub struct PreparedMove {
    publication: PreparedPublication,
    driver: Arc<FileStorageLocal>,
    src: String,
    before: Metadata,
}

#[derive(Debug)]
#[must_use]
pub enum MoveOutcome {
    Finished(Publish),
    SourceRetained { dst: String, replaced: Option<FsEntryKind>, error: Error },
}

impl PreparedMove {
    /// The caller holds the commit lock through both publication and removal.
    pub async fn commit(self) -> Result<MoveOutcome> {
        let current = tokio::fs::symlink_metadata(&self.src).await?;
        if !Self::same_source(&self.before, &current)? {
            return Err(Error::new(ErrorKind::SourceChanged).with_message("move source changed while copying"));
        }
        Self::publish_and_remove(self.publication, self.driver.remove_file(&self.src)).await
    }

    fn same_source(before: &Metadata, current: &Metadata) -> Result<bool> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            if (before.dev(), before.ino()) != (current.dev(), current.ino()) {
                return Ok(false);
            }
        }
        Ok(before.file_type() == current.file_type() && before.len() == current.len() && before.modified()? == current.modified()?)
    }

    async fn publish_and_remove(publication: PreparedPublication, remove: impl Future<Output = Result<()>>) -> Result<MoveOutcome> {
        let published = publication.publish().await?;
        match published {
            Publish::Skipped => Ok(MoveOutcome::Finished(Publish::Skipped)),
            Publish::Published { dst, replaced } => match remove.await {
                Ok(()) => Ok(MoveOutcome::Finished(Publish::Published { dst, replaced })),
                Err(error) => Ok(MoveOutcome::SourceRetained { dst, replaced, error }),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::NestedPathBuf;
    use testresult::TestResult;

    #[tokio::test]
    async fn mutation_publication_cross_device_fallback_test() -> TestResult {
        let dir = tempfile::tempdir()?;
        let storage = super::super::tests::service();
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        let source = NestedPathBuf::try_from(src.as_path())?;
        let destination = NestedPathBuf::try_from(dst.as_path())?;
        std::fs::write(&src, b"old")?;
        std::fs::write(&dst, b"existing")?;
        let fallback = |conflict| CrossDeviceMove {
            storage: &storage,
            src: &source,
            dst: &destination,
            conflict,
            before: std::fs::symlink_metadata(&src).unwrap(),
        };

        let skipped = fallback(ConflictPolicy::Skip).prepare().await?.commit().await?;
        assert!(matches!(skipped, MoveOutcome::Finished(Publish::Skipped)));
        assert_eq!(std::fs::read(&src)?, b"old");

        let pending = fallback(ConflictPolicy::Overwrite).prepare().await?;
        std::fs::write(&src, b"changed")?;
        assert_eq!(pending.commit().await.unwrap_err().kind(), &ErrorKind::SourceChanged);
        assert_eq!(std::fs::read(&src)?, b"changed");
        assert_eq!(std::fs::read(&dst)?, b"existing");

        let moved = fallback(ConflictPolicy::Overwrite).prepare().await?.commit().await?;
        assert!(matches!(
            moved,
            MoveOutcome::Finished(Publish::Published {
                replaced: Some(FsEntryKind::File),
                ..
            })
        ));
        assert!(!src.exists());
        assert_eq!(std::fs::read(&dst)?, b"changed");
        Ok(())
    }

    #[tokio::test]
    async fn mutation_publication_source_removal_failure_keeps_actual_destination_test() -> TestResult {
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("source");
        let dst = dir.path().join("file.txt");
        std::fs::write(&src, b"new")?;
        let storage = super::super::tests::service();
        for (conflict, actual, previous) in [
            (ConflictPolicy::Rename, dir.path().join("file (1).txt"), None),
            (ConflictPolicy::Overwrite, dst.clone(), Some(FsEntryKind::File)),
        ] {
            std::fs::write(&dst, b"old")?;
            let copy = storage
                .prepare_copy(&NestedPathBuf::try_from(src.as_path())?, &NestedPathBuf::try_from(dst.as_path())?, conflict)
                .await?;
            let outcome = PreparedMove::publish_and_remove(copy, async {
                assert_eq!(std::fs::read(&actual)?, b"new");
                Err(Error::new(ErrorKind::IoError))
            })
            .await?;
            let MoveOutcome::SourceRetained { dst: published, replaced, error } = outcome else {
                panic!("expected a partial move")
            };
            assert_eq!(published, actual.to_str().unwrap());
            assert_eq!(replaced, previous);
            assert_eq!(error.kind(), &ErrorKind::IoError);
            assert_eq!(std::fs::read(&src)?, b"new");
            assert_eq!(std::fs::read(actual)?, b"new");
        }
        Ok(())
    }
}
