mod operation;
mod scope;
mod upload;

pub use operation::*;
pub use scope::LibraryMutationService;
pub use upload::*;

#[cfg(test)]
pub(crate) mod tests {
    use crate::config::LibraryConfig;
    use crate::{
        config::{CoreConfig, DaemonConfig, LoggingConfig, StorageConfig},
        state::DaemonState,
    };
    use std::sync::Arc;
    use testresult::TestResult;

    pub async fn state() -> TestResult<(tempfile::TempDir, Arc<DaemonState>)> {
        state_with_clock(Default::default(), Arc::new(omnius_core_base::clock::ClockUtc)).await
    }

    pub async fn state_with_clock(
        listing: crate::config::ListingConfig,
        clock: Arc<dyn omnius_core_base::clock::Clock + Send + Sync>,
    ) -> TestResult<(tempfile::TempDir, Arc<DaemonState>)> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("library");
        std::fs::create_dir(&root)?;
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
            libraries: vec![LibraryConfig {
                id: "test".to_string(),
                name: "Test".to_string(),
                path: root,
                readonly: false,
            }],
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
