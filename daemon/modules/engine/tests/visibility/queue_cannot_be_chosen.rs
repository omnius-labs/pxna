use omnius_pxna_engine::service::{LibraryChangeDispatcher, RATING_TAG_OBSERVER};

// A write reaches its queue through the typed method of its feature; a caller cannot pick the queue and supply the work.
// omnius-lint:allow(free-fn) a compile fixture needs a function to hold the forbidden call
async fn choose(dispatcher: &LibraryChangeDispatcher) -> omnius_pxna_engine::Result<()> {
    dispatcher.command(RATING_TAG_OBSERVER, async { Ok(()) }).await
}

fn main() {
    let _ = choose;
}
