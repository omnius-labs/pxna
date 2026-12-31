use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

use tokio::sync::watch;

use crate::prelude::*;

/// Left next to the database when it failed while running, so that the next startup discards it.
pub const BROKEN_MARKER_NAME: &str = "names.db.broken";

/// Whether the index can be trusted. The writer task and the integrity check share it with the index.
pub struct Health {
    disabled: AtomicBool,
    /// The integrity check of the file has passed. Until it has, the index answers nothing.
    verified: AtomicBool,
    /// Whether the integrity check has finished, passed or not.
    checked: watch::Sender<bool>,
    /// Where the marker is left, or none for an index that was never opened.
    directory: Option<PathBuf>,
}

impl Health {
    /// The health of an index that was opened in `directory` and whose integrity is still to be checked.
    pub fn unchecked(directory: PathBuf) -> Self {
        Self {
            disabled: AtomicBool::new(false),
            verified: AtomicBool::new(false),
            checked: watch::Sender::new(false),
            directory: Some(directory),
        }
    }

    /// The health of an index that was never opened, which has nothing to check.
    pub fn disabled() -> Self {
        Self {
            disabled: AtomicBool::new(true),
            verified: AtomicBool::new(false),
            checked: watch::Sender::new(true),
            directory: None,
        }
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled.load(Ordering::Acquire)
    }

    pub fn is_serving(&self) -> bool {
        !self.is_disabled() && self.verified.load(Ordering::Acquire)
    }

    /// Records the result of the integrity check, which ends the wait of `wait_checked`.
    pub fn finish_check(&self, result: Result<()>) {
        if self.settle(result).is_some() {
            self.verified.store(true, Ordering::Release);
        }
        self.checked.send_replace(true);
    }

    pub async fn wait_checked(&self) {
        let mut checked = self.checked.subscribe();
        let _ = checked.wait_for(|done| *done).await;
    }

    /// Stops using the index for the process on an error, and marks the file so that the next startup discards it.
    pub fn settle<T>(&self, result: Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                if !self.disabled.swap(true, Ordering::AcqRel) {
                    warn!(?error, "name index failed; searching by walking until the next startup");
                    if let Some(directory) = &self.directory {
                        let _ = std::fs::write(directory.join(BROKEN_MARKER_NAME), b"");
                    }
                }
                None
            }
        }
    }

    /// Like `settle` for a read: the answer is not trusted either when the index failed while the read was running, such as in the writer.
    pub fn settle_read<T>(&self, result: Result<T>) -> Option<T> {
        self.settle(result).filter(|_| !self.is_disabled())
    }
}
