use omnius_pxna_engine::service::Engine;

// The writers that apply a change without recording it belong to the observers of the engine.
// omnius-lint:allow(free-fn) a compile fixture needs a function to hold the forbidden call
async fn bypass(engine: &Engine) -> omnius_pxna_engine::Result<()> {
    engine.shelves.moved("photos", "/a", "photos", "/b").await?;
    engine.rating_tags.forget("photos", "/a").await
}

fn main() {
    let _ = bypass;
}
