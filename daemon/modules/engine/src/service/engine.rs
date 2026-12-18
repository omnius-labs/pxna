use std::{path::PathBuf, sync::Arc, time::Duration};

use omnius_core_base::{
    clock::{Clock, ClockUtc},
    tsid::{TsidProvider, TsidProviderImpl},
};
use rand::{SeedableRng as _, rngs::ChaCha20Rng};

use crate::{
    prelude::*,
    service::{
        ArchiveOptions, ArchiveRuntime, AuthService, DatabaseBootstrap, LibraryBrowser, LibraryChangeDispatcher, LibraryConfig, LibraryMutationService, ListingConfig,
        ListingObserver, ListingSnapshots, LocalStorageDriver, MediaInfoService, MediaOptions, MediaTools, NameIndex, PreferencesService, RATING_TAG_OBSERVER, RatingTagObserver,
        RatingTagService, SHELF_OBSERVER, ScanResources, ShelfObserver, ShelfService, StorageService, ThumbnailGenerator, ThumbnailObserver, ThumbnailOptions, TimelineConfig,
        TimelineObserver, TimelineService, TreeWalker, UploadService, VideoOptions, VideoService, WorkBudget, WorkOptions, WorkPools, WorkScheduler,
    },
};

const TSID_RANDOM_BYTE_COUNT: usize = 16;

/// What the engine needs to open: where its state lives, the Libraries and the limits of each feature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfig {
    pub state_dir: PathBuf,
    pub libraries: Vec<LibraryConfig>,
    pub archive: ArchiveOptions,
    pub thumbnail: ThumbnailOptions,
    pub scheduler: WorkOptions,
    pub media: MediaOptions,
    pub video: VideoOptions,
    pub listing: ListingConfig,
    pub timeline: TimelineConfig,
}

/// The Library features and the state they keep, opened together so that every observer is registered before the first write.
pub struct Engine {
    pub conf: EngineConfig,
    pub library: Arc<LibraryBrowser>,
    pub auth: AuthService,
    pub preferences: PreferencesService,
    pub rating_tags: Arc<RatingTagService>,
    pub shelves: Arc<ShelfService>,
    pub thumbnails: ThumbnailGenerator,
    pub mutation: LibraryMutationService,
    /// Delivers the changes of the engine's own writes to the services that depend on the tree.
    pub(crate) changes: Arc<LibraryChangeDispatcher>,
    pub uploads: Arc<UploadService>,
    pub media_info: Arc<MediaInfoService>,
    /// 画像の変換と外部プロセスの枠。一覧の枠と同じ scheduler に属する。
    pub pools: WorkPools,
    pub videos: Arc<VideoService>,
    pub timeline: Arc<TimelineService>,
    /// The names of every Entry outside archives, which aggregation and the engine's own changes keep up to date.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) names: Arc<NameIndex>,
    ids: Arc<Mutex<dyn TsidProvider + Send + Sync>>,
}

impl Engine {
    pub async fn open(conf: EngineConfig) -> Result<Self> {
        Self::open_with_clock(conf, Arc::new(ClockUtc)).await
    }

    pub async fn open_with_clock(conf: EngineConfig, clock: Arc<dyn Clock + Send + Sync>) -> Result<Self> {
        for library in &conf.libraries {
            LibraryConfig::validate_id(&library.id)?;
        }
        LibraryConfig::validate_unique_ids(&conf.libraries)?;
        conf.listing.validate()?;
        conf.timeline.validate(&conf.libraries)?;
        tokio::fs::create_dir_all(&conf.state_dir).await?;
        let state_dir = conf.state_dir.clone();

        // 書き込みの staging は公開先と同じディレクトリに取るため、プロセス共通の一時ディレクトリは持たない。

        // 一覧、背景処理、サムネイルの生成の枠は、1 つの scheduler で優先度をそろえる。
        let scheduler = Arc::new(WorkScheduler::default());
        let budget = Arc::new(WorkBudget::new(&scheduler));
        let pools = WorkPools::new(&scheduler, &conf.scheduler);

        // HTTP サーバを開く前に extraction cache を開き、前回の残骸を回収しておく。
        let archive = Arc::new(ArchiveRuntime::open(conf.archive.clone(), &Self::archive_cache_dir(&state_dir), budget.clone()).await?);

        let rng = ChaCha20Rng::try_from_rng(&mut rand::rngs::SysRng).map_err(|error| Error::from_error(error, ErrorKind::UnexpectedError))?;
        let tsid_provider = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, rng, TSID_RANDOM_BYTE_COUNT)));
        let storage = Arc::new(StorageService::new(Arc::new(LocalStorageDriver::new(tsid_provider.clone(), budget.clone())), archive));
        let snapshots = ListingSnapshots::open(conf.listing.clone(), clock.clone(), &state_dir.join("listing"), budget.clone()).await;
        let names = Arc::new(NameIndex::open(&state_dir.join("listing")).await);
        let library = Arc::new(LibraryBrowser::new(
            &conf.libraries,
            storage.clone(),
            conf.archive.max_nested_depth,
            snapshots.clone(),
            names.clone(),
            budget.clone(),
        ));
        let db = DatabaseBootstrap::connect(&state_dir).await?;
        let rating_tags = Arc::new(RatingTagService::new(db.clone()).await?);
        let timeline = TimelineService::open(
            &conf.timeline,
            &conf.libraries,
            ScanResources {
                storage: storage.clone(),
                tools: MediaTools::new(conf.media.clone(), conf.thumbnail.video_timeout),
                budget: budget.clone(),
            },
            names.clone(),
            &Self::timeline_dir(&state_dir),
            clock.clone(),
        )
        .await?;
        // The migration of the Shelves alters `users`, which `AuthService` creates, and `LibraryMutation` keeps the Shelves in step with its changes.
        let auth = AuthService::new(db.clone(), clock.clone(), tsid_provider.clone()).await?;
        let shelves = Arc::new(ShelfService::new(db.clone(), clock.clone(), tsid_provider.clone()).await?);
        // The order of the observers is the fixed order in which every commit reserves its queue slots.
        let changes = Arc::new(LibraryChangeDispatcher::new());
        let media_info = Arc::new(MediaInfoService::new(conf.media.clone(), conf.thumbnail.video_timeout, budget));
        let thumbnails = ThumbnailGenerator::open(
            storage.clone(),
            &Self::thumbnail_cache_dir(&state_dir),
            conf.thumbnail.clone(),
            conf.media.clone(),
            media_info.clone(),
            pools.clone(),
        )
        .await?;
        changes.observe("listing", ListingObserver::new(snapshots.clone()))?;
        changes.observe("thumbnail", ThumbnailObserver::new(thumbnails.clone()))?;
        changes.observe("timeline", TimelineObserver::new(timeline.clone()))?;
        changes.observe(RATING_TAG_OBSERVER, RatingTagObserver::new(rating_tags.clone()))?;
        changes.observe(SHELF_OBSERVER, ShelfObserver::new(shelves.clone()))?;
        changes.freeze();
        rating_tags.attach(&changes, &library);
        shelves.attach(&changes);
        let mutation = LibraryMutationService::new(&conf.libraries, storage.clone(), conf.archive.max_nested_depth, changes.clone());
        let uploads = UploadService::new(mutation.clone(), tsid_provider.clone());
        let videos = VideoService::open(
            mutation.clone(),
            media_info.clone(),
            tsid_provider.clone(),
            &state_dir.join("video"),
            conf.video.clone(),
            &conf.media,
            pools.process_video.clone(),
        )
        .await?;
        let preferences = PreferencesService::new(db).await?;

        Ok(Self {
            conf,
            library,
            auth,
            preferences,
            rating_tags,
            shelves,
            thumbnails,
            mutation,
            changes,
            uploads,
            media_info,
            pools,
            videos,
            timeline,
            #[cfg(any(test, feature = "test-support"))]
            names,
            ids: tsid_provider,
        })
    }

    /// The name index, for a test that waits for it or reads what it holds; its writers are not reachable from outside the engine.
    #[cfg(feature = "test-support")]
    pub fn names(&self) -> &Arc<NameIndex> {
        &self.names
    }

    /// Keeps the worker of one observer busy until the hold is released, for tests of the order of writes behind an earlier change.
    #[cfg(feature = "test-support")]
    pub async fn hold_queue(&self, observer: &'static str) -> Result<crate::service::QueueHold> {
        self.changes.hold(observer).await
    }

    /// The slots of `observer`'s queue that are taken.
    #[cfg(feature = "test-support")]
    pub fn queue_taken_slots(&self, observer: &'static str) -> usize {
        self.changes.taken_slots(observer)
    }

    /// The identifiers of the engine's sessions and Operations share one provider, which a caller tracking its own records may use too.
    pub fn ids(&self) -> Arc<Mutex<dyn TsidProvider + Send + Sync>> {
        self.ids.clone()
    }

    /// The walker of trees, which a caller that tracks its own Operations drives.
    pub fn walker(&self) -> TreeWalker {
        TreeWalker::new(self.mutation.clone())
    }

    /// Applies what the accepted writes committed, within `deadline`, once no request writes any more.
    pub async fn shutdown(&self, deadline: Duration) -> Result<()> {
        self.changes.shutdown(deadline).await
    }

    fn archive_cache_dir(state_dir: &std::path::Path) -> PathBuf {
        state_dir.join("storage").join("archive")
    }

    fn timeline_dir(state_dir: &std::path::Path) -> PathBuf {
        state_dir.join("timeline")
    }

    fn thumbnail_cache_dir(state_dir: &std::path::Path) -> PathBuf {
        state_dir.join("thumbnail")
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use testresult::TestResult;

    use super::*;
    use crate::{
        model::{DisplayValueSet, DisplayValues, FolderSetting},
        service::library::mutation::tests::state,
    };

    #[tokio::test]
    async fn metadata_handles_cannot_write_after_the_engine_stops_test() -> TestResult {
        let (_dir, engine) = state().await?;
        std::fs::write(engine.conf.libraries[0].path.join("a.png"), b"x")?;
        let ratings = engine.rating_tags.clone();
        let shelves = engine.shelves.clone();
        engine.shutdown(Duration::from_secs(10)).await?;
        drop(engine);

        let rating = ratings.set_rating("user", "test", "/a.png", Some(Rating::Good)).await.unwrap_err();
        let setting = FolderSetting {
            library_id: "test".to_string(),
            path: "/a".to_string(),
            display: DisplayValues {
                wide: Some(DisplayValueSet {
                    tile_size: Some(3),
                    ..DisplayValueSet::default()
                }),
                ..DisplayValues::default()
            },
        };
        let folder = shelves.put_folder_setting("user", &setting).await.unwrap_err();
        assert_eq!(rating.kind(), &ErrorKind::UnexpectedError);
        assert_eq!(folder.kind(), &ErrorKind::UnexpectedError);
        Ok(())
    }
}
