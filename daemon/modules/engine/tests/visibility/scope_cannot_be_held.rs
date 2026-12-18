use omnius_pxna_engine::service::Engine;
use tokio_util::sync::CancellationToken;

// The scope of an operation is lent to the walk of the engine; a caller cannot open one to keep.
// omnius-lint:allow(free-fn) a compile fixture needs a function to hold the forbidden call
async fn hold(engine: &Engine) -> omnius_pxna_engine::Result<()> {
    engine.mutation.execute(&CancellationToken::new(), async |_scope| Ok(())).await
}

fn main() {
    let _ = hold;
}
