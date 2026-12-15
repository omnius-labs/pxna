use std::sync::Arc;

use omnius_pxna_engine::service::StorageService;

use crate::service::mutation::{LibraryChange, LibraryChangeObserver};

/// Keeps representative selections from outliving a change.
///
/// For now it advances the storage-wide browse generation, which discards every selection.
pub struct ThumbnailObserver {
    storage: Arc<StorageService>,
}

impl ThumbnailObserver {
    pub fn new(storage: Arc<StorageService>) -> Self {
        Self { storage }
    }
}

impl LibraryChangeObserver for ThumbnailObserver {
    type State = ();

    async fn on_change(&mut self, _state: &mut Self::State, _change: &LibraryChange) {
        self.storage.invalidate_browse_caches();
    }

    async fn on_complete(&mut self, _state: Self::State) {}
}
