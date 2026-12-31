use std::{path::PathBuf, sync::Arc, time::Duration};

use rand::{SeedableRng as _, rngs::ChaCha20Rng};

use omnius_core_base::{
    clock::{Clock, ClockUtc},
    tsid::{TsidProvider, TsidProviderImpl},
};

use crate::{
    core::{
        media::{ExternalImageDecoder, Ffmpeg, HeifDec, MediaOptions, ffprobe::Ffprobe},
        nfs::driver::{
            archive::{ArchiveOptions, ArchiveRuntime},
            local::FileStorageLocal,
        },
        work::{IoPools, WorkOptions, WorkPools, WorkScheduler},
    },
    prelude::*,
    service::{
        auth::AuthService,
        database::DatabaseBootstrap,
        library::{
            LibraryBrowser, LibraryConfig,
            mutation::{
                LibraryChangeDispatcher, LibraryMutationService, TreeWalker,
                observer::{ListingObserver, RATING_TAG_OBSERVER, RatingTagObserver, SHELF_OBSERVER, ShelfObserver, ThumbnailObserver, TimelineObserver},
            },
        },
        listing::{ListingConfig, ListingSnapshots, NameIndex},
        media::MediaInfoService,
        preferences::PreferencesService,
        rating_tags::RatingTagService,
        shelves::ShelfService,
        storage::StorageService,
        thumbnail::{ThumbnailGenerator, ThumbnailOptions},
        timeline::{ScanResources, TimelineConfig, TimelineService},
        upload::UploadService,
        video::{VideoOptions, VideoService},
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
        let io_pools = Arc::new(IoPools::new(&scheduler));
        let pools = WorkPools::new(&scheduler, &conf.scheduler);

        // HTTP サーバを開く前に extraction cache を開き、前回の残骸を回収しておく。
        let archive = Arc::new(ArchiveRuntime::open(conf.archive.clone(), &Self::archive_cache_dir(&state_dir), io_pools.clone()).await?);

        let rng = ChaCha20Rng::try_from_rng(&mut rand::rngs::SysRng).map_err(|error| Error::from_error(error, ErrorKind::UnexpectedError))?;
        let tsid_provider = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, rng, TSID_RANDOM_BYTE_COUNT)));
        let storage = Arc::new(StorageService::new(Arc::new(FileStorageLocal::new(tsid_provider.clone(), io_pools.clone())), archive));
        let snapshots = ListingSnapshots::open(conf.listing.clone(), clock.clone(), &state_dir.join("listing"), io_pools.clone()).await;
        let names = Arc::new(NameIndex::open(&state_dir.join("listing")).await);
        let library = Arc::new(LibraryBrowser::new(
            &conf.libraries,
            storage.clone(),
            conf.archive.max_nested_depth,
            snapshots.clone(),
            names.clone(),
            io_pools.clone(),
        ));
        let db = DatabaseBootstrap::connect(&state_dir).await?;
        let rating_tags = Arc::new(RatingTagService::new(db.clone()).await?);
        let media_timeout = conf.thumbnail.video_timeout;
        let ffprobe = Ffprobe::new(conf.media.ffprobe_path.clone(), media_timeout);
        let timeline = TimelineService::open(
            &conf.timeline,
            &conf.libraries,
            ScanResources {
                storage: storage.clone(),
                ffprobe: ffprobe.clone(),
                io_pools: io_pools.clone(),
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
        let media_info = Arc::new(MediaInfoService::new(ffprobe, io_pools));
        let ffmpeg = Ffmpeg::new(conf.media.ffmpeg_path.clone(), media_timeout);
        let external_images = ExternalImageDecoder::new(ffmpeg.clone(), HeifDec::new(conf.media.heif_dec_path.clone(), media_timeout));
        let thumbnails = ThumbnailGenerator::open(
            storage.clone(),
            &Self::thumbnail_cache_dir(&state_dir),
            conf.thumbnail.clone(),
            ffmpeg,
            external_images,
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
            ids: tsid_provider,
        })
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
    use tokio::{sync::oneshot, task::JoinHandle};
    use tokio_util::sync::CancellationToken;

    use crate::{
        model::{DisplayValueSet, DisplayValues, FolderSetting, Rating, SessionTransport, ShelfLocation},
        service::library::mutation::tests::state,
    };

    use super::*;

    /// Turns a wait that would never end into a failure of the test.
    const HANG: Duration = Duration::from_secs(30);

    fn folder_setting(path: &str, tile_size: u8) -> FolderSetting {
        FolderSetting {
            library_id: "test".to_string(),
            path: path.to_string(),
            display: DisplayValues {
                wide: Some(DisplayValueSet {
                    tile_size: Some(tile_size),
                    ..DisplayValueSet::default()
                }),
                ..DisplayValues::default()
            },
        }
    }

    /// Keeps the worker of `observer` busy until the returned sender is used, so that what its queue receives afterwards waits.
    async fn hold(engine: &Engine, observer: &'static str) -> TestResult<(oneshot::Sender<()>, JoinHandle<Result<()>>)> {
        let (started, running) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let changes = engine.changes.clone();
        let held = tokio::spawn(async move {
            changes
                .command(observer, async move {
                    started.send(()).ok();
                    released.await.ok();
                    Ok(())
                })
                .await
        });
        tokio::time::timeout(HANG, running).await??;
        Ok((release, held))
    }

    /// The result of a task that has to end.
    async fn joined<T>(task: JoinHandle<Result<T>>) -> TestResult<T> {
        Ok(tokio::time::timeout(HANG, task).await???)
    }

    fn location(path: &str) -> ShelfLocation {
        ShelfLocation {
            library_id: "test".to_string(),
            path: path.to_string(),
        }
    }

    #[tokio::test]
    async fn metadata_written_after_a_blocked_delete_survives_and_reads_answer() -> TestResult {
        let (_dir, engine) = state().await?;
        let victim = engine.conf.libraries[0].path.join("victim.png");
        std::fs::write(&victim, b"old")?;
        let user = engine.auth.create_owner("owner", "password1", SessionTransport::Bearer).await?.user.id;
        engine.shelves.create_default(&user, &[location("/")]).await?;
        engine.rating_tags.set_rating(&user, "test", "/victim.png", Some(Rating::Bad)).await?;
        engine.rating_tags.set_entry_tags(&user, "test", "/victim.png", &["old".to_string()]).await?;
        engine.shelves.put_folder_setting(&user, &folder_setting("/victim.png", 1)).await?;

        let (release_ratings, ratings_held) = hold(&engine, RATING_TAG_OBSERVER).await?;
        let (release_shelves, shelves_held) = hold(&engine, SHELF_OBSERVER).await?;
        let (removed, removal) = oneshot::channel();
        let mutation = engine.mutation.clone();
        let victim_for_delete = victim.clone();
        let delete = tokio::spawn(async move {
            mutation
                .execute(&CancellationToken::new(), async |scope| {
                    scope.remove_file("test", &victim_for_delete).await?;
                    removed.send(()).ok();
                    Ok(())
                })
                .await
        });
        // A commit returns after it has sent its change, so the change waits behind the held work now.
        tokio::time::timeout(HANG, removal).await??;

        // The same path is created again before the delete's change has been applied.
        std::fs::write(&victim, b"new")?;
        let rating = {
            let service = engine.rating_tags.clone();
            let user = user.clone();
            tokio::spawn(async move { service.set_rating(&user, "test", "/victim.png", Some(Rating::Good)).await })
        };
        let tags = {
            let service = engine.rating_tags.clone();
            let user = user.clone();
            tokio::spawn(async move { service.set_entry_tags(&user, "test", "/victim.png", &["new".to_string()]).await })
        };
        let setting = {
            let service = engine.shelves.clone();
            let user = user.clone();
            let setting = folder_setting("/victim.png", 2);
            tokio::spawn(async move { service.put_folder_setting(&user, &setting).await })
        };
        // Reads answer from their databases and snapshots while the queues are blocked.
        let saved_rating = tokio::time::timeout(HANG, engine.rating_tags.rating(&user, "test", "/victim.png")).await??;
        assert_eq!(saved_rating, Some(Rating::Bad), "the old rating remains until the delete is applied");
        let saved_tags = tokio::time::timeout(HANG, engine.rating_tags.entry_tags(&user, "test", "/victim.png")).await??;
        assert_eq!(saved_tags, ["old".to_string()]);
        let settings = tokio::time::timeout(HANG, engine.shelves.folder_settings(&user)).await??;
        assert_eq!(settings, [folder_setting("/victim.png", 1)]);
        let shelves = tokio::time::timeout(HANG, engine.shelves.list(&user)).await??;
        assert_eq!(shelves[0].name, "Timeline", "a list does not wait once the default Shelf exists");
        let folder = tokio::time::timeout(HANG, engine.library.get_folder("test", "/")).await??;
        assert_eq!(folder.path, "/");

        assert!(
            !rating.is_finished() && !tags.is_finished() && !setting.is_finished(),
            "the writes wait behind the delete's change in their observer queues"
        );

        release_ratings.send(()).ok();
        release_shelves.send(()).ok();
        joined(ratings_held).await?;
        joined(shelves_held).await?;
        joined(delete).await?;
        joined(rating).await?;
        joined(tags).await?;
        joined(setting).await?;

        assert_eq!(
            engine.rating_tags.rating(&user, "test", "/victim.png").await?,
            Some(Rating::Good),
            "the rating written after the delete survives it"
        );
        assert_eq!(
            engine.rating_tags.entry_tags(&user, "test", "/victim.png").await?,
            ["new".to_string()],
            "the tags written after the delete survive it"
        );
        assert_eq!(
            engine.shelves.folder_settings(&user).await?,
            [folder_setting("/victim.png", 2)],
            "the folder setting written after the delete survives it"
        );
        engine.shutdown(HANG).await?;
        Ok(())
    }

    #[tokio::test]
    async fn shelf_creation_waits_behind_the_shelf_queue_and_reads_do_not() -> TestResult {
        let (_dir, engine) = state().await?;
        let user = engine.auth.create_owner("owner", "password1", SessionTransport::Bearer).await?.user.id;
        let (release, held) = hold(&engine, SHELF_OBSERVER).await?;
        let shelves = engine.shelves.clone();
        let user_for_task = user.clone();
        let creating = tokio::spawn(async move {
            shelves
                .create_default(
                    &user_for_task,
                    &[ShelfLocation {
                        library_id: "test".to_string(),
                        path: "/".to_string(),
                    }],
                )
                .await
        });
        // A creation that passed the queue would end within a few reads, so many reads go by before the queue moves on.
        for _ in 0..200 {
            let settings = tokio::time::timeout(HANG, engine.shelves.folder_settings(&user)).await??;
            assert!(settings.is_empty(), "reads do not wait for the Shelf queue");
            assert!(!creating.is_finished(), "creating the default Shelf waits behind the earlier work in the Shelf queue");
        }

        release.send(()).ok();
        joined(held).await?;
        joined(creating).await?;
        let shelves = engine.shelves.list(&user).await?;
        assert_eq!(shelves.len(), 1);
        assert_eq!(shelves[0].name, "Timeline");
        assert_eq!(engine.shelves.default_shelf_id(&user).await?, Some(shelves[0].id.clone()));
        engine.shutdown(HANG).await?;
        Ok(())
    }

    #[tokio::test]
    async fn metadata_handles_cannot_write_after_the_engine_stops() -> TestResult {
        let (_dir, engine) = state().await?;
        std::fs::write(engine.conf.libraries[0].path.join("a.png"), b"x")?;
        let ratings = engine.rating_tags.clone();
        let shelves = engine.shelves.clone();
        engine.shutdown(HANG).await?;
        drop(engine);

        let rating = ratings.set_rating("user", "test", "/a.png", Some(Rating::Good)).await.unwrap_err();
        let folder = shelves.put_folder_setting("user", &folder_setting("/a", 3)).await.unwrap_err();
        assert_eq!(rating.kind(), &ErrorKind::UnexpectedError);
        assert_eq!(folder.kind(), &ErrorKind::UnexpectedError);
        Ok(())
    }
}
