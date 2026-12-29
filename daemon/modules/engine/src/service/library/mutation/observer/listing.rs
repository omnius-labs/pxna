use std::sync::Arc;

use crate::{
    prelude::*,
    service::{
        library::mutation::{ChangeEndpoint, LibraryChange, LibraryChangeObserver},
        listing::{ListingInvalidation, ListingSnapshots},
    },
};

/// Discards the snapshots and summaries of every listing an operation changed, when the operation completes.
pub(crate) struct ListingObserver {
    snapshots: Arc<ListingSnapshots>,
}

impl ListingObserver {
    pub fn new(snapshots: Arc<ListingSnapshots>) -> Self {
        Self { snapshots }
    }

    fn include(invalidation: &mut ListingInvalidation, endpoint: &ChangeEndpoint) {
        for view in &endpoint.views {
            if view.covers_root() {
                invalidation.include_library(&view.library);
            } else if let Err(error) = invalidation.include_entry(&view.library, &view.path) {
                warn!(library = view.library, path = view.path, ?error, "listing: cannot record a change");
                invalidation.include_library(&view.library);
            }
        }
    }
}

impl LibraryChangeObserver for ListingObserver {
    type State = ListingInvalidation;

    async fn on_change(&mut self, state: &mut Self::State, change: &LibraryChange) {
        match change {
            LibraryChange::FileCreated(at)
            | LibraryChange::FileModified(at)
            | LibraryChange::FileDeleted(at)
            | LibraryChange::FolderCreated(at)
            | LibraryChange::FolderDeleted(at) => Self::include(state, at),
            LibraryChange::Moved { from, to, .. } | LibraryChange::FolderMoved { from, to, .. } => {
                Self::include(state, from);
                Self::include(state, to);
            }
        }
    }

    async fn on_complete(&mut self, state: Self::State) {
        self.snapshots.invalidate(&state).await;
    }
}
