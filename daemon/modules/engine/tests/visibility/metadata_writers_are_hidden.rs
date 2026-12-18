use omnius_pxna_engine::service::{Engine, TimelineIndex};

// A caller cannot rewrite the timeline or the name index behind the record of a change.
// omnius-lint:allow(free-fn) a compile fixture needs a function to hold the forbidden calls
async fn bypass(engine: &Engine) {
    let _ = engine.timeline.removed("photos", "/a.png").await;
    let _ = engine.timeline.renamed("photos", "/a.png", "/b.png").await;
    engine.names.remove("photos", "/a.png").await;
    let index = TimelineIndex::open(std::path::Path::new("x")).await;
    let _ = index.unwrap().remove("photos", "/a.png").await;
}

fn main() {
    let _ = bypass;
}
