//! How the daemon changes the tree under a Library and keeps everything that depends on it in step
//! (Library Mutation Design).

mod change;
mod dispatcher;
#[cfg(test)]
mod observed;
mod observer;
mod operation;
#[cfg(test)]
mod order;
mod scope;
mod upload;

pub use change::*;
pub use dispatcher::*;
pub use observer::*;
pub use operation::*;
pub use scope::*;
pub use upload::*;

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use crate::{
        config::{CoreConfig, DaemonConfig, LibraryConfig, LoggingConfig, StorageConfig},
        state::DaemonState,
    };
    use testresult::TestResult;

    pub async fn state() -> TestResult<(tempfile::TempDir, Arc<DaemonState>)> {
        state_with_clock(Default::default(), Arc::new(omnius_core_base::clock::ClockUtc)).await
    }

    pub async fn state_with_clock(
        listing: crate::config::ListingConfig,
        clock: Arc<dyn omnius_core_base::clock::Clock + Send + Sync>,
    ) -> TestResult<(tempfile::TempDir, Arc<DaemonState>)> {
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

    /// A daemon whose Libraries `libraries` names, given the folder `library` under the temporary directory, which exists.
    /// Folders for other roots are the test's to make.
    pub async fn state_with_libraries(
        listing: crate::config::ListingConfig,
        clock: Arc<dyn omnius_core_base::clock::Clock + Send + Sync>,
        libraries: impl FnOnce(&std::path::Path) -> Vec<LibraryConfig>,
    ) -> TestResult<(tempfile::TempDir, Arc<DaemonState>)> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("library");
        std::fs::create_dir(&root)?;
        let libraries = libraries(&root);
        for library in &libraries {
            std::fs::create_dir_all(&library.path)?;
        }
        let conf = DaemonConfig {
            distribution: crate::distribution::Distribution::Source,
            update: crate::service::update::UpdateConfig::default(),
            core: CoreConfig {
                state_dir: dir.path().join("state"),
                listen_addr: "127.0.0.1:0".to_string(),
            },
            logging: LoggingConfig {
                level: "info".to_string(),
                json: false,
                file: None,
                performance: false,
            },
            libraries,
            storage: StorageConfig { archive: Default::default() },
            listing,
            timeline: Default::default(),
            thumbnail: Default::default(),
            scheduler: Default::default(),
            media: Default::default(),
            video: Default::default(),
            web: Default::default(),
        };
        Ok((dir, Arc::new(DaemonState::new_with_clock(conf, clock).await?)))
    }
}
