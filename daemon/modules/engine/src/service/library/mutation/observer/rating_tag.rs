use std::sync::Arc;

use crate::service::library::mutation::{ChangeEndpoint, LibraryChange, LibraryChangeObserver, ViewMove, observer::MetadataRetry};
use crate::service::rating_tags::RatingTagService;

/// Keeps path-keyed ratings and tags with their Entries: forgets them where an Entry was removed or replaced, and carries them on moves.
pub(crate) struct RatingTagObserver {
    rating_tags: Arc<RatingTagService>,
}

impl RatingTagObserver {
    pub fn new(rating_tags: Arc<RatingTagService>) -> Self {
        Self { rating_tags }
    }

    async fn forget(&self, endpoint: &ChangeEndpoint) {
        for view in &endpoint.views {
            MetadataRetry::idempotent("forget ratings and tags", &view.path, || self.rating_tags.forget(&view.library, &view.path)).await;
        }
    }
}

impl LibraryChangeObserver for RatingTagObserver {
    type State = ();

    async fn on_change(&mut self, _state: &mut Self::State, change: &LibraryChange) {
        match change {
            LibraryChange::FileDeleted(at) | LibraryChange::FolderDeleted(at) | LibraryChange::FileModified(at) => self.forget(at).await,
            LibraryChange::Moved { from, to, replaced, .. } => {
                let moves = from.moves_to(to);
                for movement in &moves {
                    match movement {
                        ViewMove::Carry { from, to } => {
                            MetadataRetry::once(
                                "carry ratings and tags",
                                &from.path,
                                self.rating_tags.moved(&from.library, &from.path, &to.library, &to.path),
                            )
                            .await;
                        }
                        ViewMove::Forget(view) => {
                            MetadataRetry::idempotent("forget ratings and tags", &view.path, || self.rating_tags.forget(&view.library, &view.path)).await;
                        }
                    }
                }
                // A carried move clears its own destination. Any other view of a replaced file loses the old file's marks.
                if *replaced {
                    for view in to
                        .views
                        .iter()
                        .filter(|view| !moves.iter().any(|movement| matches!(movement, ViewMove::Carry { to, .. } if to == view)))
                    {
                        MetadataRetry::idempotent("forget ratings and tags", &view.path, || self.rating_tags.forget(&view.library, &view.path)).await;
                    }
                }
            }
            // A creation has no marks yet, and a folder's children carry their own.
            LibraryChange::FileCreated(_) | LibraryChange::FolderCreated(_) | LibraryChange::FolderMoved { .. } => {}
        }
    }

    async fn on_complete(&mut self, _state: Self::State) {}
}
