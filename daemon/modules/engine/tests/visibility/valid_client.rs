use std::time::Duration;

use omnius_pxna_engine::{
    model::Rating,
    service::{ConflictPolicy, Engine, EngineConfig},
};

// A caller of the engine writes through the typed features and shuts the engine down; it never names a queue or a scope.
// omnius-lint:allow(free-fn) a compile fixture needs a function to hold the forbidden call
async fn client(conf: EngineConfig) -> omnius_pxna_engine::Result<()> {
    let engine = Engine::open(conf).await?;
    engine.mutation.write("photos", "/a.txt", b"a", ConflictPolicy::Fail).await?;
    engine.mutation.create_folder("photos", "/folder", false).await?;
    engine.rating_tags.set_rating("user", "photos", "/a.txt", Some(Rating::Good)).await?;
    engine.rating_tags.set_entry_tags("user", "photos", "/a.txt", &["tag".to_string()]).await?;
    let _walker = engine.walker();
    engine.shutdown(Duration::from_secs(1)).await
}

fn main() {
    let _ = client;
}
