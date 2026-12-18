use std::sync::Arc;

use omnius_pxna_engine::service::{LibraryChange, LibraryChangeDispatcher, LibraryChangeObserver};

struct Late;

impl LibraryChangeObserver for Late {
    type State = ();

    async fn on_change(&mut self, _state: &mut Self::State, _change: &LibraryChange) {}

    async fn on_complete(&mut self, _state: Self::State) {}
}

// The observers are registered while the engine is assembled; no caller registers one afterwards.
fn main() {
    let dispatcher = Arc::new(LibraryChangeDispatcher::new());
    dispatcher.observe("late", Late).unwrap();
}
