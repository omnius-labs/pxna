use std::{ops::Deref, sync::Arc};

use omnius_core_base::clock::{Clock, ClockUtc};
use omnius_pxna_engine::service::engine::Engine;

use crate::{
    config::DaemonConfig,
    interface::features::sockets::image::{ImageSocketLimits, ImageSockets},
    prelude::*,
    usecase::{operation::OperationService, update::UpdateService},
};

/// The engine and what only the daemon keeps around it: its configuration, the Operation records, the update check and the open image sockets.
/// The Library features are the engine's, which this derefs to.
pub struct DaemonState {
    pub conf: DaemonConfig,
    engine: Engine,
    pub operations: Arc<OperationService>,
    /// The update check and the last release it found (design.md §9.5).
    pub update: Arc<UpdateService>,
    /// The open image sockets, their limits, and the signal that closes them at shutdown.
    pub image_sockets: Arc<ImageSockets>,
}

impl Deref for DaemonState {
    type Target = Engine;

    fn deref(&self) -> &Engine {
        &self.engine
    }
}

impl DaemonState {
    pub async fn new(conf: DaemonConfig) -> Result<Self> {
        Self::new_with_clock(conf, Arc::new(ClockUtc)).await
    }

    pub async fn new_with_clock(conf: DaemonConfig, clock: Arc<dyn Clock + Send + Sync>) -> Result<Self> {
        let engine = Engine::open_with_clock(conf.engine(), clock).await?;
        let operations = OperationService::new(engine.walker(), engine.ids());
        let update = Arc::new(UpdateService::for_config(&conf));
        Ok(Self {
            conf,
            engine,
            operations,
            update,
            image_sockets: ImageSockets::new(ImageSocketLimits::default()),
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use testresult::TestResult;

    use omnius_pxna_engine::service::{library::LibraryConfig, listing::ListingConfig};
    use omnius_pxna_engine::{
        model::EntryView,
        service::{
            library::mutation::{DeleteRequest, EntryRef, TransferDestination, TransferRequest},
            storage::ConflictPolicy,
        },
    };

    use crate::{
        config::{CoreConfig, DaemonConfig, LoggingConfig, StorageConfig, WebConfig},
        distribution::Distribution,
        usecase::update::UpdateConfig,
    };

    use super::DaemonState;

    /// Requests as the use cases take them, built without a transport.
    pub struct TestRequests;

    impl TestRequests {
        fn entry(library: &str, path: &str, folder: bool) -> EntryRef {
            EntryRef {
                library_id: library.to_string(),
                path: path.to_string(),
                view: Some(if folder { EntryView::Folder } else { EntryView::File }),
            }
        }

        /// A transfer of `sources` (library, path, whether named as a folder) to `destination`, which names `libraryId` and `path` or `folderPath`.
        pub fn transfer(sources: &[(&str, &str, bool)], destination: serde_json::Value, conflict: &str) -> TransferRequest {
            let text = |key: &str| destination.get(key).and_then(|value| value.as_str()).map(str::to_string);
            TransferRequest {
                sources: sources.iter().map(|(library, path, folder)| Self::entry(library, path, *folder)).collect(),
                destination: TransferDestination {
                    library_id: text("libraryId").unwrap_or_default(),
                    path: text("path"),
                    folder_path: text("folderPath"),
                },
                conflict: match conflict {
                    "skip" => ConflictPolicy::Skip,
                    "overwrite" => ConflictPolicy::Overwrite,
                    "rename" => ConflictPolicy::Rename,
                    _ => ConflictPolicy::Fail,
                },
            }
        }

        /// A non-recursive deletion of the files `paths` of `library`.
        pub fn delete_files(library: &str, paths: &[&str]) -> DeleteRequest {
            DeleteRequest {
                targets: paths.iter().map(|path| Self::entry(library, path, false)).collect(),
                recursive: false,
            }
        }
    }

    pub async fn state() -> TestResult<(tempfile::TempDir, Arc<DaemonState>)> {
        state_with_libraries(Default::default(), Arc::new(omnius_core_base::clock::ClockUtc), |root| {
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
        listing: ListingConfig,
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
            distribution: Distribution::Source,
            update: UpdateConfig::default(),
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
            web: WebConfig::default(),
        };
        Ok((dir, Arc::new(DaemonState::new_with_clock(conf, clock).await?)))
    }
}
