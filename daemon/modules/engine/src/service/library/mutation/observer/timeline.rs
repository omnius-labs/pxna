use std::{collections::HashMap, sync::Arc};

use crate::{
    prelude::*,
    service::{
        library::mutation::{ChangeEndpoint, LibraryChange, LibraryChangeObserver, LibraryView},
        timeline::TimelineService,
    },
};

/// Keeps the timeline and the name index in step with changes. Deletions and moves apply as they arrive;
/// new contents are left to range aggregation, which starts when the operation completes.
pub(crate) struct TimelineObserver {
    timeline: Arc<TimelineService>,
}

/// The paths of each Library that exist after the operation and need range aggregation.
pub(crate) type Reconcile = HashMap<String, Vec<String>>;

impl TimelineObserver {
    pub fn new(timeline: Arc<TimelineService>) -> Self {
        Self { timeline }
    }

    fn reconcile(state: &mut Reconcile, view: &LibraryView) {
        state.entry(view.library.clone()).or_default().push(view.path.clone());
    }

    /// After a failed update, aggregation of the parent range repairs what the change left behind.
    fn repair(state: &mut Reconcile, view: &LibraryView, error: Error) {
        warn!(
            library = view.library,
            path = view.path,
            ?error,
            "timeline: cannot apply a change; aggregating its range again"
        );
        let parent = view.path.rsplit_once('/').map(|(parent, _)| parent).filter(|parent| !parent.is_empty()).unwrap_or("/");
        state.entry(view.library.clone()).or_default().push(parent.to_string());
    }

    async fn remove(&self, state: &mut Reconcile, endpoint: &ChangeEndpoint) {
        for view in &endpoint.views {
            if let Err(error) = self.timeline.removed(&view.library, &view.path).await {
                Self::repair(state, view, error);
            }
        }
    }

    async fn arrive(&self, state: &mut Reconcile, view: &LibraryView, replaced: bool) {
        if replaced && let Err(error) = self.timeline.replaced(&view.library, &view.path).await {
            Self::repair(state, view, error);
        }
        Self::reconcile(state, view);
    }
}

impl LibraryChangeObserver for TimelineObserver {
    type State = Reconcile;

    async fn on_change(&mut self, state: &mut Self::State, change: &LibraryChange) {
        match change {
            LibraryChange::FileCreated(at) | LibraryChange::FolderCreated(at) => {
                for view in &at.views {
                    self.arrive(state, view, false).await;
                }
            }
            LibraryChange::FileModified(at) => {
                for view in &at.views {
                    self.arrive(state, view, true).await;
                }
            }
            LibraryChange::FileDeleted(at) | LibraryChange::FolderDeleted(at) => self.remove(state, at).await,
            LibraryChange::Moved { from, to, replaced, .. } => {
                // A Library that sees both ends rekeys its rows, which keeps their timeline dates.
                for source in &from.views {
                    match to.entry_view(&source.library).filter(|_| !source.covers_root()) {
                        Some(destination) => {
                            if let Err(error) = self.timeline.renamed(&source.library, &source.path, &destination.path).await {
                                Self::repair(state, source, error);
                            }
                            Self::reconcile(state, destination);
                        }
                        _ => {
                            if let Err(error) = self.timeline.removed(&source.library, &source.path).await {
                                Self::repair(state, source, error);
                            }
                        }
                    }
                }
                for destination in &to.views {
                    if destination.covers_root() || from.entry_view(&destination.library).is_none() {
                        self.arrive(state, destination, *replaced).await;
                    }
                }
            }
            // The children have moved already, so only the folder's own name leaves the source.
            LibraryChange::FolderMoved { from, to, .. } => {
                self.remove(state, from).await;
                for view in &to.views {
                    Self::reconcile(state, view);
                }
            }
        }
    }

    async fn on_complete(&mut self, state: Self::State) {
        for (library, paths) in state {
            self.timeline.reconcile(&library, &paths);
        }
    }
}
