//! How the daemon changes the tree under a Library and keeps everything that depends on it in step
//! (Library Mutation Design).

mod change;
mod dispatcher;
pub(crate) mod observer;
mod scope;
mod walk;

pub(crate) use change::*;
pub(crate) use dispatcher::*;
pub use scope::*;
pub use walk::*;

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use testresult::TestResult;

    use crate::service::{
        engine::{Engine, EngineConfig},
        library::LibraryConfig,
        listing::ListingConfig,
    };

    pub async fn state() -> TestResult<(tempfile::TempDir, Arc<Engine>)> {
        state_with_clock(Default::default(), Arc::new(omnius_core_base::clock::ClockUtc)).await
    }

    pub async fn state_with_clock(listing: ListingConfig, clock: Arc<dyn omnius_core_base::clock::Clock + Send + Sync>) -> TestResult<(tempfile::TempDir, Arc<Engine>)> {
        state_with_libraries(listing, clock, |root| {
            vec![LibraryConfig {
                id: "test".to_string(),
                name: "Test".to_string(),
                path: root.to_path_buf(),
                readonly: false,
            }]
        })
        .await
    }

    /// An engine whose Libraries `libraries` names, given the folder `library` under the temporary directory, which exists.
    /// Folders for other roots are the test's to make.
    pub async fn state_with_libraries(
        listing: ListingConfig,
        clock: Arc<dyn omnius_core_base::clock::Clock + Send + Sync>,
        libraries: impl FnOnce(&std::path::Path) -> Vec<LibraryConfig>,
    ) -> TestResult<(tempfile::TempDir, Arc<Engine>)> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("library");
        std::fs::create_dir(&root)?;
        let libraries = libraries(&root);
        for library in &libraries {
            std::fs::create_dir_all(&library.path)?;
        }
        let conf = EngineConfig {
            state_dir: dir.path().join("state"),
            libraries,
            archive: Default::default(),
            thumbnail: Default::default(),
            scheduler: Default::default(),
            media: Default::default(),
            video: Default::default(),
            listing,
            timeline: Default::default(),
        };
        Ok((dir, Arc::new(Engine::open_with_clock(conf, clock).await?)))
    }
}
