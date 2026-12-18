use omnius_pxna_engine::service::{LibraryMutationService, StorageService};

// A caller cannot assemble a writer that records nothing, nor reach the raw file operations of storage.
// omnius-lint:allow(free-fn) a compile fixture needs a function to hold the forbidden call
fn assemble() {
    let storage = StorageService::new(unimplemented!(), unimplemented!());
    let _ = LibraryMutationService::new(&[], std::sync::Arc::new(storage), 1, unimplemented!());
}

fn main() {
    let _ = assemble;
}
