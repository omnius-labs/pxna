use std::sync::Arc;

use crate::{
    core::nfs::{
        ConflictPolicy, Publish, StagingFile,
        driver::{FileStorageDriver as _, local::FileStorageLocal},
    },
    prelude::*,
};

/// A move across filesystems whose copy is staged next to the destination and not yet published.
///
/// Dropping it discards the staged copy and leaves the source in place.
pub(crate) struct PreparedMove {
    pub(super) staging: StagingFile,
    pub(super) src: String,
    pub(super) driver: Arc<FileStorageLocal>,
}

impl PreparedMove {
    /// Publishes the staged copy and then removes the source, as one unit.
    ///
    /// The source is the only other copy, so it goes only after the published name has reached the disk; `stage_move` has synced the content.
    /// A failure to sync the name or to remove the source does not undo the publication; it is returned in the outcome with the actual destination.
    /// Dropping this future after the publication leaves both files, so callers run it to completion.
    pub async fn commit(self, conflict: ConflictPolicy) -> Result<MoveOutcome> {
        let publish = self.staging.publish(conflict).await?;
        let source_removal = match publish {
            Publish::Published { ref dst, .. } => match self.driver.sync_name(dst).await {
                Ok(()) => self.driver.remove_file(&self.src).await,
                Err(error) => Err(error),
            },
            Publish::Skipped => Ok(()),
        };
        Ok(MoveOutcome { publish, source_removal })
    }
}

/// What a move of one file did.
#[derive(Debug)]
pub(crate) struct MoveOutcome {
    /// The publication at the destination, with the actual name after a conflict.
    pub publish: Publish,
    /// The result of removing the source after publishing across filesystems. The source stays on an error.
    /// `Ok(())` also when nothing was removed separately: after a rename, a copy or a skip.
    pub source_removal: Result<()>,
}
