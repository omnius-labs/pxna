//! The observers that keep each service in step with Library changes (Library Mutation Design §4.2).

mod listing;
mod rating_tag;
mod shelf;
mod thumbnail;
mod timeline;

pub use listing::ListingObserver;
pub use rating_tag::RatingTagObserver;
pub use shelf::ShelfObserver;
pub use thumbnail::ThumbnailObserver;
pub use timeline::TimelineObserver;

/// The queue name of the RatingTag observer, to which rating and tag commands are sent.
pub const RATING_TAG_OBSERVER: &str = "rating_tag";
/// The queue name of the Shelf observer, to which Shelf and folder setting commands are sent.
pub const SHELF_OBSERVER: &str = "shelf";

use crate::prelude::*;

/// How an observer applies a metadata write that failed.
struct MetadataRetry;

impl MetadataRetry {
    const ATTEMPTS: usize = 3;

    /// Repeats a write that gives the same result however often it runs, so that a failure whose outcome is unknown, such as a commit
    /// that reported an error after it took effect, does no harm.
    async fn idempotent<F, Fut>(what: &'static str, view: &str, mut write: F)
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = crate::Result<()>>,
    {
        for attempt in 1..=Self::ATTEMPTS {
            match write().await {
                Ok(()) => return,
                Err(error) if attempt == Self::ATTEMPTS => warn!(what, view, ?error, "library change: cannot update metadata"),
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(50 * attempt as u64)).await,
            }
        }
    }

    /// Runs a write once. A move clears its destination before it carries the rows, so repeating it after a commit that took effect
    /// would clear the rows it had carried.
    async fn once<Fut>(what: &'static str, view: &str, write: Fut)
    where
        Fut: std::future::Future<Output = crate::Result<()>>,
    {
        if let Err(error) = write.await {
            warn!(what, view, ?error, "library change: cannot update metadata");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::Arc};

    use crate::{
        model::{DisplayValueSet, DisplayValues, FolderSetting, Rating, ShelfFilter, ShelfInput, ShelfLocation, ShelfScope, ShelfType},
        service::{AuthService, RatingTagService, ShelfService},
    };
    use omnius_core_base::{
        clock::{Clock, ClockUtc},
        tsid::{TsidProvider, TsidProviderImpl},
    };
    use rand::{SeedableRng as _, rngs::ChaCha20Rng};
    use testresult::TestResult;

    use super::*;
    use crate::service::{
        DatabaseBootstrap, LibraryConfig,
        library::mutation::{ChangeEndpoint, LibraryChange, LibraryChangeObserver as _, LibraryRoots},
        listing::ListingInvalidation,
    };

    const USER: &str = "u1";

    /// Libraries over one tree: `data` and `same` have the same root, `sub` is rooted at the folder `sub` of that root,
    /// and `ro` is a read-only Library rooted at the folder `sub/ro`.
    struct Views {
        roots: LibraryRoots,
    }

    impl Views {
        fn new() -> Self {
            let library = |id: &str, path: &str, readonly: bool| LibraryConfig {
                id: id.to_string(),
                name: id.to_string(),
                path: Path::new(path).to_path_buf(),
                readonly,
            };
            Self {
                roots: LibraryRoots::new(&[
                    library("data", "/srv/data", false),
                    library("same", "/srv/data", false),
                    library("sub", "/srv/data/sub", false),
                    library("ro", "/srv/data/sub/ro", true),
                ]),
            }
        }

        fn at(&self, requested: &str, path: &str) -> ChangeEndpoint {
            self.roots.endpoint(requested, Path::new(path)).expect("the path is inside the requested Library")
        }
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        rating_tags: Arc<RatingTagService>,
        shelves: Arc<ShelfService>,
    }

    impl Fixture {
        async fn new() -> TestResult<Self> {
            let dir = tempfile::tempdir()?;
            let db = DatabaseBootstrap::connect(dir.path()).await?;
            let clock = Arc::new(ClockUtc);
            let tsid: Arc<Mutex<dyn TsidProvider + Send + Sync>> = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16)));
            // The Shelves alter the table `users`, which `AuthService` creates.
            AuthService::new(db.clone(), clock.clone(), tsid.clone()).await?;
            Ok(Self {
                _dir: dir,
                rating_tags: Arc::new(RatingTagService::new(db.clone()).await?),
                shelves: Arc::new(ShelfService::new(db, clock, tsid).await?),
            })
        }

        async fn rate(&self, library: &str, path: &str, rating: Rating) -> TestResult {
            Ok(self.rating_tags.set_rating(USER, library, path, Some(rating)).await?)
        }

        async fn rating(&self, library: &str, path: &str) -> TestResult<Option<Rating>> {
            Ok(self.rating_tags.rating(USER, library, path).await?)
        }

        async fn set_tile(&self, library: &str, path: &str, tile_size: u8) -> TestResult {
            let setting = FolderSetting {
                library_id: library.to_string(),
                path: path.to_string(),
                display: DisplayValues {
                    wide: Some(DisplayValueSet {
                        tile_size: Some(tile_size),
                        ..DisplayValueSet::default()
                    }),
                    ..DisplayValues::default()
                },
            };
            Ok(self.shelves.put_folder_setting(USER, &setting).await?)
        }

        /// The folder settings as `(library, path, tile size)` rows, to compare with `tiles`.
        fn rows(rows: &[(&str, &str, u8)]) -> Vec<(String, String, u8)> {
            rows.iter().map(|(library, path, tile)| (library.to_string(), path.to_string(), *tile)).collect()
        }

        async fn tiles(&self) -> TestResult<Vec<(String, String, u8)>> {
            Ok(self
                .shelves
                .folder_settings(USER)
                .await?
                .into_iter()
                .map(|setting| (setting.library_id, setting.path, setting.display.wide.and_then(|set| set.tile_size).unwrap_or_default()))
                .collect())
        }
    }

    #[tokio::test]
    async fn mutation_observers_rating_tag_carries_a_move_through_equal_and_nested_roots() -> TestResult {
        let (fixture, views) = (Fixture::new().await?, Views::new());
        for (library, path, rating) in [
            ("sub", "/a.jpg", Rating::Good),
            ("data", "/sub/a.jpg", Rating::Bad),
            ("same", "/sub/a.jpg", Rating::Good),
            ("data", "/b.jpg", Rating::Bad),
            ("data", "/other.jpg", Rating::Good),
        ] {
            fixture.rate(library, path, rating).await?;
        }

        let mut observer = RatingTagObserver::new(fixture.rating_tags.clone());
        let change = LibraryChange::Moved {
            from: views.at("sub", "/srv/data/sub/a.jpg"),
            to: views.at("data", "/srv/data/b.jpg"),
            folder: false,
            replaced: true,
        };
        observer.on_change(&mut (), &change).await;

        assert_eq!(
            fixture.rating("data", "/b.jpg").await?,
            Some(Rating::Good),
            "the requested pair carries its marks over what the destination had"
        );
        assert_eq!(fixture.rating("sub", "/a.jpg").await?, None);
        assert_eq!(
            fixture.rating("same", "/b.jpg").await?,
            Some(Rating::Good),
            "a Library that sees both ends moves its own marks within itself"
        );
        assert_eq!(fixture.rating("same", "/sub/a.jpg").await?, None);
        assert_eq!(
            fixture.rating("data", "/sub/a.jpg").await?,
            None,
            "each destination view is used once, so the other view of the source forgets"
        );
        assert_eq!(fixture.rating("data", "/other.jpg").await?, Some(Rating::Good), "unrelated marks stay");
        Ok(())
    }

    #[tokio::test]
    async fn a_deleted_or_replaced_file_loses_its_marks_in_every_view() -> TestResult {
        let views = Views::new();
        for (change, at) in [
            ("deleted", LibraryChange::FileDeleted(views.at("data", "/srv/data/sub/x.jpg"))),
            ("replaced", LibraryChange::FileModified(views.at("data", "/srv/data/sub/x.jpg"))),
            (
                // The source is outside `sub`, so no mark is carried into it and the old one has to be forgotten.
                "moved over",
                LibraryChange::Moved {
                    from: views.at("data", "/srv/data/y.jpg"),
                    to: views.at("data", "/srv/data/sub/x.jpg"),
                    folder: false,
                    replaced: true,
                },
            ),
        ] {
            let fixture = Fixture::new().await?;
            for (library, path) in [("sub", "/x.jpg"), ("data", "/sub/x.jpg"), ("same", "/sub/x.jpg"), ("data", "/x.jpg")] {
                fixture.rate(library, path, Rating::Good).await?;
            }

            RatingTagObserver::new(fixture.rating_tags.clone()).on_change(&mut (), &at).await;

            for (library, path) in [("sub", "/x.jpg"), ("data", "/sub/x.jpg"), ("same", "/sub/x.jpg")] {
                assert_eq!(fixture.rating(library, path).await?, None, "{change}: {library}:{path}");
            }
            assert_eq!(
                fixture.rating("data", "/x.jpg").await?,
                Some(Rating::Good),
                "{change}: a sibling that shares only a name is unrelated"
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn mutation_observers_rating_tag_follows_a_deletion_into_a_read_only_nested_library() -> TestResult {
        let (fixture, views) = (Fixture::new().await?, Views::new());
        for (library, path) in [("ro", "/x.jpg"), ("sub", "/ro/x.jpg"), ("data", "/sub/ro/x.jpg"), ("same", "/sub/ro/x.jpg")] {
            fixture.rate(library, path, Rating::Good).await?;
        }

        let mut observer = RatingTagObserver::new(fixture.rating_tags.clone());
        observer.on_change(&mut (), &LibraryChange::FileDeleted(views.at("data", "/srv/data/sub/ro/x.jpg"))).await;

        for (library, path) in [("ro", "/x.jpg"), ("sub", "/ro/x.jpg"), ("data", "/sub/ro/x.jpg"), ("same", "/sub/ro/x.jpg")] {
            assert_eq!(
                fixture.rating(library, path).await?,
                None,
                "{library}:{path}: the mapping grants no write permission, but the marks still follow the entry"
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn mutation_observers_rating_tag_clears_a_whole_library_when_its_root_is_removed() -> TestResult {
        let (fixture, views) = (Fixture::new().await?, Views::new());
        fixture.rate("sub", "/deep/a.jpg", Rating::Good).await?;
        fixture.rate("data", "/sub/deep/a.jpg", Rating::Good).await?;
        fixture.rate("data", "/keep.jpg", Rating::Good).await?;

        let mut observer = RatingTagObserver::new(fixture.rating_tags.clone());
        observer.on_change(&mut (), &LibraryChange::FolderDeleted(views.at("data", "/srv/data/sub"))).await;

        assert_eq!(fixture.rating("sub", "/deep/a.jpg").await?, None, "the nested root was covered by the removed subtree");
        assert_eq!(fixture.rating("data", "/sub/deep/a.jpg").await?, None);
        assert_eq!(fixture.rating("data", "/keep.jpg").await?, Some(Rating::Good));
        Ok(())
    }

    #[tokio::test]
    async fn mutation_observers_rating_tag_ignores_creations_and_the_folder_itself_when_children_moved() -> TestResult {
        let (fixture, views) = (Fixture::new().await?, Views::new());
        fixture.rate("data", "/dst/kept.jpg", Rating::Good).await?;
        fixture.rate("data", "/src/child.jpg", Rating::Good).await?;

        let mut observer = RatingTagObserver::new(fixture.rating_tags.clone());
        observer.on_change(&mut (), &LibraryChange::FileCreated(views.at("data", "/srv/data/dst/new.jpg"))).await;
        observer
            .on_change(
                &mut (),
                &LibraryChange::FolderMoved {
                    from: views.at("data", "/srv/data/src"),
                    to: views.at("data", "/srv/data/dst"),
                    merged: true,
                },
            )
            .await;

        assert_eq!(
            fixture.rating("data", "/dst/kept.jpg").await?,
            Some(Rating::Good),
            "a merge keeps what the destination holds"
        );
        assert_eq!(
            fixture.rating("data", "/src/child.jpg").await?,
            Some(Rating::Good),
            "the children carry their own marks as their own changes"
        );
        Ok(())
    }

    #[tokio::test]
    async fn mutation_observers_shelf_carries_folder_settings_and_keeps_locations() -> TestResult {
        let (fixture, views) = (Fixture::new().await?, Views::new());
        for (library, path, tile) in [("sub", "/dir", 1), ("data", "/sub/dir", 2), ("same", "/sub/dir", 3), ("data", "/dir2", 4)] {
            fixture.set_tile(library, path, tile).await?;
        }
        let input = ShelfInput {
            name: "s".to_string(),
            shelf_type: ShelfType::Normal,
            scope: ShelfScope {
                locations: ["/dir2", "/sub/dir"]
                    .iter()
                    .map(|path| ShelfLocation {
                        library_id: "data".to_string(),
                        path: path.to_string(),
                    })
                    .collect(),
                exclude_patterns: Vec::new(),
            },
            filter: ShelfFilter::default(),
            display: DisplayValues::default(),
        };
        fixture.shelves.create(USER, &input).await?;

        let mut observer = ShelfObserver::new(fixture.shelves.clone());
        let rename = LibraryChange::Moved {
            from: views.at("sub", "/srv/data/sub/dir"),
            to: views.at("data", "/srv/data/dir2"),
            folder: true,
            replaced: false,
        };
        observer.on_change(&mut (), &rename).await;

        assert_eq!(
            fixture.tiles().await?,
            Fixture::rows(&[("data", "/dir2", 1), ("same", "/dir2", 3)]),
            "the settings follow the move in every view that sees both ends"
        );
        let locations = |shelves: Vec<crate::model::Shelf>| {
            shelves
                .into_iter()
                .flat_map(|shelf| shelf.scope.locations)
                .map(|location| location.path)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            locations(fixture.shelves.list(USER).await?),
            ["/dir2", "/sub/dir"],
            "a location that named the destination keeps naming it, and a source view that is not carried is forgotten like a deletion, which keeps locations"
        );

        observer.on_change(&mut (), &LibraryChange::FolderDeleted(views.at("data", "/srv/data/dir2"))).await;
        assert_eq!(
            fixture.tiles().await?,
            Fixture::rows(&[("same", "/dir2", 3)]).into_iter().filter(|row| row.1 != "/dir2").collect::<Vec<_>>(),
            "a deletion clears the settings of every view"
        );
        assert_eq!(
            locations(fixture.shelves.list(USER).await?),
            ["/dir2", "/sub/dir"],
            "a deletion leaves the Shelf locations in place"
        );
        Ok(())
    }

    #[tokio::test]
    async fn mutation_observers_shelf_keeps_the_destination_settings_when_a_folder_leaves_its_source() -> TestResult {
        let (fixture, views) = (Fixture::new().await?, Views::new());
        for (path, tile) in [("/src", 1), ("/src/child", 2), ("/dst", 3)] {
            fixture.set_tile("data", path, tile).await?;
        }

        let mut observer = ShelfObserver::new(fixture.shelves.clone());
        observer
            .on_change(
                &mut (),
                &LibraryChange::FolderMoved {
                    from: views.at("data", "/srv/data/src"),
                    to: views.at("data", "/srv/data/dst"),
                    merged: true,
                },
            )
            .await;

        assert_eq!(
            fixture.tiles().await?,
            Fixture::rows(&[("data", "/dst", 3), ("data", "/src/child", 2)]),
            "the merged destination keeps its own settings, and the children carry theirs as their own changes"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_folder_setting_is_cleared_where_an_entry_is_created_replaced_or_removed() -> TestResult {
        let views = Views::new();
        let at = || views.at("data", "/srv/data/a");
        for change in [
            LibraryChange::FileCreated(at()),
            LibraryChange::FileModified(at()),
            LibraryChange::FileDeleted(at()),
            LibraryChange::FolderCreated(at()),
        ] {
            let fixture = Fixture::new().await?;
            fixture.set_tile("data", "/a", 1).await?;
            fixture.set_tile("same", "/a", 2).await?;

            ShelfObserver::new(fixture.shelves.clone()).on_change(&mut (), &change).await;

            assert!(fixture.tiles().await?.is_empty(), "{change:?}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn mutation_observers_shelf_clears_a_whole_library_when_its_root_is_removed() -> TestResult {
        let (fixture, views) = (Fixture::new().await?, Views::new());
        for (library, path, tile) in [("sub", "/deep", 1), ("data", "/sub/deep", 2), ("data", "/keep", 3)] {
            fixture.set_tile(library, path, tile).await?;
        }

        let mut observer = ShelfObserver::new(fixture.shelves.clone());
        observer.on_change(&mut (), &LibraryChange::FolderDeleted(views.at("data", "/srv/data/sub"))).await;

        assert_eq!(
            fixture.tiles().await?,
            Fixture::rows(&[("data", "/keep", 3)]),
            "the nested root was covered by the removed subtree"
        );
        Ok(())
    }

    #[tokio::test]
    async fn mutation_observers_listing_invalidates_every_view_and_ancestor() -> TestResult {
        let views = Views::new();
        let clock: Arc<dyn Clock + Send + Sync> = Arc::new(ClockUtc);
        let (_dir, snapshots) = crate::service::listing::test_support::snapshots(Default::default(), clock).await;
        let mut observer = ListingObserver::new(snapshots);
        let mut state = ListingInvalidation::default();

        observer
            .on_change(
                &mut state,
                &LibraryChange::Moved {
                    from: views.at("sub", "/srv/data/sub/a/x.jpg"),
                    to: views.at("data", "/srv/data/b/y.jpg"),
                    folder: false,
                    replaced: false,
                },
            )
            .await;
        for (library, path) in [
            ("sub", "/"),
            ("sub", "/a"),
            ("data", "/sub"),
            ("data", "/sub/a"),
            ("same", "/sub/a"),
            ("data", "/b"),
            ("same", "/"),
        ] {
            assert!(state.affects(library, path), "{library}:{path}");
        }
        assert!(!state.affects("sub", "/b"), "a Library that does not see the destination is unaffected there");

        let mut removed = ListingInvalidation::default();
        observer.on_change(&mut removed, &LibraryChange::FolderDeleted(views.at("data", "/srv/data/sub"))).await;
        assert!(
            removed.affects("sub", "/anything"),
            "a removed subtree that holds a root affects every listing of that Library"
        );
        assert!(removed.affects("data", "/"));
        Ok(())
    }

    #[tokio::test]
    async fn mutation_observers_thumbnail_forgets_the_representative_a_change_touched_and_keeps_the_others() -> TestResult {
        use crate::{
            model::{ImageAnchorPositionType, ImageFormatType, ImageResizeType, NestedPathBuf},
            service::{ThumbnailRequest, ThumbnailVariant, WorkClass},
        };

        let (_dir, state) = crate::service::library::mutation::tests::state().await?;
        let root = state.conf.libraries[0].path.clone();
        let write = |folder: &Path, name: &str| -> TestResult {
            let mut output = Vec::new();
            image::RgbaImage::from_pixel(8, 8, image::Rgba([10, 20, 30, 255])).write_to(&mut std::io::Cursor::new(&mut output), image::ImageFormat::Png)?;
            std::fs::create_dir_all(folder)?;
            std::fs::write(folder.join(name), output)?;
            // The folder keeps the modification time it had, so that only the change itself can tell the selection apart.
            filetime::set_file_mtime(folder, filetime::FileTime::from_unix_time(100, 0))?;
            Ok(())
        };
        let request = ThumbnailRequest {
            variant: ThumbnailVariant::Thumbnail,
            width: Some(8),
            height: Some(8),
            format: ImageFormatType::Png,
            resize: ImageResizeType::Crop,
            anchor: ImageAnchorPositionType::Center,
            class: WorkClass::Foreground,
        };
        let key = |folder: &Path| {
            let (state, request, path) = (state.clone(), request.clone(), NestedPathBuf::try_from(folder).expect("a local path"));
            async move { state.thumbnails.generate(&path, &request).await.map(|thumbnail| thumbnail.key) }
        };
        let (changed, other) = (root.join("changed"), root.join("other"));
        write(&changed, "b.png")?;
        write(&other, "b.png")?;
        let (changed_before, other_before) = (key(&changed).await?, key(&other).await?);

        // `a.png` is the representative once the folder is selected again, while the folders look unchanged to anything that compares their times.
        write(&changed, "a.png")?;
        write(&other, "a.png")?;
        assert_eq!(key(&changed).await?, changed_before, "a held selection is not replaced until the observer is told");
        let mut observer = ThumbnailObserver::new(state.thumbnails.clone());
        let created = LibraryRoots::new(&state.conf.libraries).endpoint("test", &changed.join("a.png"))?;
        observer.on_change(&mut (), &LibraryChange::FileCreated(created)).await;

        assert_ne!(key(&changed).await?, changed_before, "the folder that holds the new file selects again");
        assert_eq!(key(&other).await?, other_before, "a folder the change did not touch keeps its held selection");
        Ok(())
    }

    #[tokio::test]
    async fn mutation_observers_state_delivers_a_change_to_every_observer_and_drains_at_shutdown() -> TestResult {
        let (_dir, state) = crate::service::library::mutation::tests::state().await?;
        let root = state.conf.libraries[0].path.clone();
        for name in ["gone.jpg", "kept.jpg"] {
            std::fs::write(root.join(name), name)?;
        }
        state.rating_tags.set_rating(USER, "test", "/gone.jpg", Some(Rating::Good)).await?;
        state.rating_tags.set_rating(USER, "test", "/kept.jpg", Some(Rating::Good)).await?;

        let setting = FolderSetting {
            library_id: "test".to_string(),
            path: "/gone.jpg".to_string(),
            display: DisplayValues::default(),
        };
        state.shelves.put_folder_setting(USER, &setting).await?;

        let operation = state.changes.open().await?;
        let slots = state.changes.reserve().await?;
        slots.send(
            operation.share().id(),
            LibraryChange::FileDeleted(ChangeEndpoint {
                path: root.join("gone.jpg"),
                views: vec![crate::service::library::mutation::LibraryView {
                    library: "test".to_string(),
                    path: "/gone.jpg".to_string(),
                }],
            }),
        );
        operation.finish().await?;

        assert_eq!(
            state.rating_tags.rating(USER, "test", "/gone.jpg").await?,
            None,
            "the RatingTag observer applied the deletion before finish returned"
        );
        assert_eq!(state.rating_tags.rating(USER, "test", "/kept.jpg").await?, Some(Rating::Good));
        assert!(state.shelves.folder_settings(USER).await?.is_empty(), "the Shelf observer applied it too");
        state.changes.shutdown(std::time::Duration::from_secs(10)).await?;
        assert!(state.changes.open().await.is_err(), "no operation opens after shutdown");
        Ok(())
    }
}
