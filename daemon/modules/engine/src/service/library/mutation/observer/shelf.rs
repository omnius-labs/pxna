use std::sync::Arc;

use crate::service::library::mutation::{ChangeEndpoint, LibraryChange, LibraryChangeObserver, ViewMove, observer::MetadataRetry};
use crate::service::shelves::ShelfService;

/// Keeps folder settings and Shelf locations with their folders (design.md §6.5): settings are cleared where an Entry was removed, replaced or created,
/// locations stay on deletion, and both follow moves.
pub(crate) struct ShelfObserver {
    shelves: Arc<ShelfService>,
}

impl ShelfObserver {
    pub fn new(shelves: Arc<ShelfService>) -> Self {
        Self { shelves }
    }

    async fn forget(&self, endpoint: &ChangeEndpoint) {
        for view in &endpoint.views {
            MetadataRetry::idempotent("forget folder settings", &view.path, || self.shelves.forget(&view.library, &view.path)).await;
        }
    }

    /// Applies a move to every view. `folder_only` carries only the folder's own settings and locations, for a folder whose children moved one by one.
    async fn carry(&self, from: &ChangeEndpoint, to: &ChangeEndpoint, folder_only: bool) {
        let moves = from.moves_to(to);
        for movement in &moves {
            match movement {
                ViewMove::Carry { from, to } if folder_only => {
                    MetadataRetry::idempotent("carry folder settings", &from.path, || {
                        self.shelves.moved_folder(&from.library, &from.path, &to.library, &to.path)
                    })
                    .await;
                }
                ViewMove::Carry { from, to } => {
                    MetadataRetry::once("carry folder settings", &from.path, self.shelves.moved(&from.library, &from.path, &to.library, &to.path)).await;
                }
                ViewMove::Forget(view) => {
                    MetadataRetry::idempotent("forget folder settings", &view.path, || self.shelves.forget(&view.library, &view.path)).await;
                }
            }
        }
        // Something arrived at every other view of the destination, so settings left there no longer apply. A merged folder keeps its own.
        if !folder_only {
            for view in to
                .views
                .iter()
                .filter(|view| !moves.iter().any(|movement| matches!(movement, ViewMove::Carry { to, .. } if to == view)))
            {
                MetadataRetry::idempotent("forget folder settings", &view.path, || self.shelves.forget(&view.library, &view.path)).await;
            }
        }
    }
}

impl LibraryChangeObserver for ShelfObserver {
    type State = ();

    async fn on_change(&mut self, _state: &mut Self::State, change: &LibraryChange) {
        match change {
            LibraryChange::FileCreated(at)
            | LibraryChange::FileModified(at)
            | LibraryChange::FileDeleted(at)
            | LibraryChange::FolderCreated(at)
            | LibraryChange::FolderDeleted(at) => self.forget(at).await,
            LibraryChange::Moved { from, to, .. } => self.carry(from, to, false).await,
            LibraryChange::FolderMoved { from, to, .. } => self.carry(from, to, true).await,
        }
    }

    async fn on_complete(&mut self, _state: Self::State) {}
}
