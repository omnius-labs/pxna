use crate::service::library::mutation::{ChangeEndpoint, LibraryChange, LibraryChangeObserver};
use crate::service::thumbnail::ThumbnailGenerator;

/// Keeps representative selections from outliving a change, by the paths the change touched.
pub(crate) struct ThumbnailObserver {
    thumbnails: ThumbnailGenerator,
}

impl ThumbnailObserver {
    pub fn new(thumbnails: ThumbnailGenerator) -> Self {
        Self { thumbnails }
    }

    fn forget(&self, endpoint: &ChangeEndpoint) {
        self.thumbnails.forget_selections(&endpoint.path);
    }
}

impl LibraryChangeObserver for ThumbnailObserver {
    type State = ();

    async fn on_change(&mut self, _state: &mut Self::State, change: &LibraryChange) {
        match change {
            LibraryChange::FileCreated(at)
            | LibraryChange::FileModified(at)
            | LibraryChange::FileDeleted(at)
            | LibraryChange::FolderCreated(at)
            | LibraryChange::FolderDeleted(at) => self.forget(at),
            LibraryChange::Moved { from, to, .. } | LibraryChange::FolderMoved { from, to, .. } => {
                self.forget(from);
                self.forget(to);
            }
        }
    }

    async fn on_complete(&mut self, _state: Self::State) {}
}
