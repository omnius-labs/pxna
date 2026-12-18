//! That each feature keeps its data across a reopened database and applies a change whole or not at all (Design §4.1).

use omnius_core_base::error::OmniError as _;
use omnius_pxna_engine::{
    ErrorKind,
    model::{DisplayValueSet, DisplayValues, FolderSetting, Preferences, Rating, SessionTransport, ShelfLocation},
    service::{DatabaseBootstrap, Engine, EngineConfig, LibraryConfig},
};
use sqlx::SqlitePool;
use testresult::TestResult;

struct Database {
    dir: tempfile::TempDir,
}

impl Database {
    /// A Library `photos` that holds the images `a/x.png` and `a.png` and the note `note.txt`, the Entries that ratings and tags may name.
    fn new() -> TestResult<Self> {
        let database = Self { dir: tempfile::tempdir()? };
        let root = database.dir.path().join("library");
        std::fs::create_dir_all(root.join("a"))?;
        for name in ["a/x.png", "a.png", "note.txt"] {
            std::fs::write(root.join(name), b"x")?;
        }
        Ok(database)
    }

    /// Opens the engine on the same state directory, as a daemon that starts again does.
    async fn open(&self) -> TestResult<Engine> {
        Ok(Engine::open(EngineConfig {
            state_dir: self.dir.path().join("state"),
            libraries: vec![LibraryConfig {
                id: "photos".to_string(),
                name: "Photos".to_string(),
                path: self.dir.path().join("library"),
                readonly: false,
            }],
            archive: Default::default(),
            thumbnail: Default::default(),
            scheduler: Default::default(),
            media: Default::default(),
            video: Default::default(),
            listing: Default::default(),
            timeline: Default::default(),
        })
        .await?)
    }

    /// A second connection to the file, for a test that injects a failure into it.
    async fn connection(&self) -> TestResult<SqlitePool> {
        Ok(DatabaseBootstrap::connect(self.dir.path().join("state")).await?)
    }
}

// omnius-lint:allow(free-fn) build plain fixtures shared by every test in this file
fn location(library_id: &str, path: &str) -> ShelfLocation {
    ShelfLocation {
        library_id: library_id.to_string(),
        path: path.to_string(),
    }
}

// omnius-lint:allow(free-fn) build plain fixtures shared by every test in this file
fn setting(library_id: &str, path: &str, tile_size: u8) -> FolderSetting {
    FolderSetting {
        library_id: library_id.to_string(),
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

// omnius-lint:allow(free-fn) build plain fixtures shared by every test in this file
fn names(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

#[tokio::test]
async fn architecture_repo_a_reopened_database_keeps_users_preferences_shelves_settings_and_marks_test() -> TestResult {
    let database = Database::new()?;
    let first = database.open().await?;
    let owner = first.auth.create_owner("owner", "password1", SessionTransport::Bearer).await?;
    let user = owner.user.id.clone();

    let mut preferences = Preferences::default();
    preferences.wide.tile_size = 4;
    first.preferences.put(&preferences).await?;
    first.shelves.create_default(&user, &[location("photos", "/a")]).await?;
    first.shelves.put_folder_setting(&user, &setting("photos", "/a", 3)).await?;
    first.rating_tags.set_rating(&user, "photos", "/a/x.png", Some(Rating::Good)).await?;
    first.rating_tags.set_entry_tags(&user, "photos", "/a/x.png", &names(&["trip", "sea"])).await?;
    first.shutdown(std::time::Duration::from_secs(10)).await?;
    drop(first);

    let second = database.open().await?;
    assert!(second.auth.is_initialized().await?);
    assert!(second.auth.authenticate(&owner.token).await?.is_some(), "the session of the first run is still valid");
    assert_eq!(second.preferences.get().await?, preferences);
    let shelves = second.shelves.list(&user).await?;
    assert_eq!(shelves.len(), 1, "the default Shelf is created once");
    assert_eq!(shelves[0].scope.locations, [location("photos", "/a")]);
    assert_eq!(second.shelves.default_shelf_id(&user).await?, Some(shelves[0].id.clone()));
    let settings = second.shelves.folder_settings(&user).await?;
    assert_eq!(settings, [setting("photos", "/a", 3)]);
    assert_eq!(second.rating_tags.rating(&user, "photos", "/a/x.png").await?, Some(Rating::Good));
    assert_eq!(second.rating_tags.entry_tags(&user, "photos", "/a/x.png").await?, names(&["sea", "trip"]));
    Ok(())
}

#[tokio::test]
async fn architecture_repo_a_failure_midway_through_a_tag_replacement_leaves_the_old_tags_test() -> TestResult {
    let database = Database::new()?;
    let services = database.open().await?;
    let user = services.auth.create_owner("owner", "password1", SessionTransport::Bearer).await?.user.id;
    services.rating_tags.set_entry_tags(&user, "photos", "/a.png", &names(&["old", "kept"])).await?;

    sqlx::query("CREATE TRIGGER inject_tag_failure BEFORE INSERT ON tags WHEN NEW.name = 'zzz' BEGIN SELECT RAISE(ABORT, 'injected'); END")
        .execute(&database.connection().await?)
        .await?;
    let failed = services.rating_tags.set_entry_tags(&user, "photos", "/a.png", &names(&["new", "zzz"])).await;
    assert!(failed.is_err(), "the replacement fails after it removed the old rows and added a new one");

    assert_eq!(services.rating_tags.entry_tags(&user, "photos", "/a.png").await?, names(&["kept", "old"]));
    assert_eq!(services.rating_tags.tags(&user).await?, names(&["kept", "old"]), "no word of the failed write remains");
    Ok(())
}

#[tokio::test]
async fn architecture_repo_a_rating_or_tag_names_only_an_existing_image_or_video_test() -> TestResult {
    let database = Database::new()?;
    let engine = database.open().await?;
    let user = engine.auth.create_owner("owner", "password1", SessionTransport::Bearer).await?.user.id;

    for path in ["/note.txt", "/a"] {
        let rating = engine.rating_tags.set_rating(&user, "photos", path, Some(Rating::Good)).await.unwrap_err();
        assert_eq!(rating.kind(), &ErrorKind::InvalidInput, "{path} is not an image or a video");
        let tags = engine.rating_tags.set_entry_tags(&user, "photos", path, &names(&["trip"])).await.unwrap_err();
        assert!(tags.kind() == &ErrorKind::InvalidInput || tags.kind() == &ErrorKind::NotFound, "{path}");
    }
    let missing = engine.rating_tags.set_rating(&user, "photos", "/missing.png", Some(Rating::Good)).await.unwrap_err();
    assert_eq!(missing.kind(), &ErrorKind::NotFound);
    let unknown = engine.rating_tags.set_rating(&user, "other", "/a.png", Some(Rating::Good)).await.unwrap_err();
    assert_eq!(unknown.kind(), &ErrorKind::NotFound);
    assert_eq!(engine.rating_tags.rating(&user, "photos", "/note.txt").await?, None, "a refused write stores nothing");
    assert_eq!(engine.rating_tags.tags(&user).await?, Vec::<String>::new());
    Ok(())
}

#[tokio::test]
async fn architecture_repo_metadata_handles_cannot_write_after_the_engine_stops_test() -> TestResult {
    let database = Database::new()?;
    let engine = database.open().await?;
    let user = engine.auth.create_owner("owner", "password1", SessionTransport::Bearer).await?.user.id;
    let ratings = engine.rating_tags.clone();
    let shelves = engine.shelves.clone();
    engine.shutdown(std::time::Duration::from_secs(10)).await?;
    drop(engine);

    let rating = ratings.set_rating(&user, "photos", "/a.png", Some(Rating::Good)).await.unwrap_err();
    let folder = shelves.put_folder_setting(&user, &setting("photos", "/a", 3)).await.unwrap_err();
    assert_eq!(rating.kind(), &ErrorKind::UnexpectedError);
    assert_eq!(folder.kind(), &ErrorKind::UnexpectedError);
    assert_eq!(ratings.rating(&user, "photos", "/a.png").await?, None);
    assert!(shelves.folder_settings(&user).await?.is_empty());
    Ok(())
}
