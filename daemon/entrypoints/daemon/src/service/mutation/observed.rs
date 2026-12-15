//! What the observers leave behind when an operation changes the tree, seen through the operations that cause it:
//! ratings, folder settings and the paths they belong to.

use std::{path::PathBuf, sync::Arc, time::Duration};

use omnius_core_base::clock::ClockUtc;
use omnius_pxna_engine::model::{DisplayValueSet, DisplayValues, FolderSetting, Rating, ShelfFilter, ShelfInput, ShelfLocation, ShelfScope, ShelfType};
use omnius_pxna_interface::models;
use serde_json::json;
use testresult::TestResult;

use crate::{config::LibraryConfig, service::mutation::tests::state_with_libraries, state::DaemonState};

const USER: &str = "u1";

/// Libraries over a temporary tree: `test`; `same` with the same root; `inner` rooted at its folder `inner`; `ro`, read-only, rooted at its folder `ro`;
/// and `other` beside them.
struct World {
    _dir: tempfile::TempDir,
    state: Arc<DaemonState>,
    root: PathBuf,
    other: PathBuf,
}

impl World {
    async fn new() -> TestResult<Self> {
        let (dir, state) = state_with_libraries(Default::default(), Arc::new(ClockUtc), |root| {
            let library = |id: &str, path: PathBuf, readonly: bool| LibraryConfig {
                id: id.to_string(),
                name: id.to_string(),
                path,
                readonly,
            };
            vec![
                library("test", root.to_path_buf(), false),
                library("same", root.to_path_buf(), false),
                library("inner", root.join("inner"), false),
                library("ro", root.join("ro"), true),
                library("other", root.parent().expect("the library folder has a parent").join("other"), false),
            ]
        })
        .await?;
        let root = state.conf.libraries[0].path.clone();
        let other = state.conf.libraries[4].path.clone();
        Ok(Self { _dir: dir, state, root, other })
    }

    fn write(&self, library: &str, relative: &str, content: &[u8]) -> TestResult {
        let path = if library == "other" { self.other.join(relative) } else { self.root.join(relative) };
        std::fs::create_dir_all(path.parent().expect("a file has a folder"))?;
        std::fs::write(path, content)?;
        Ok(())
    }

    async fn rate(&self, library: &str, path: &str) -> TestResult {
        Ok(self.state.rating_tags.set_rating(USER, library, path, Some(Rating::Good)).await?)
    }

    async fn rated(&self, library: &str, path: &str) -> TestResult<bool> {
        Ok(self.state.rating_tags.rating(USER, library, path).await?.is_some())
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
        Ok(self.state.shelves.put_folder_setting(USER, &setting).await?)
    }

    /// Saves a Shelf that names these folders.
    async fn locate(&self, places: &[(&str, &str)]) -> TestResult {
        let input = ShelfInput {
            name: "s".to_string(),
            shelf_type: ShelfType::Normal,
            scope: ShelfScope {
                locations: places
                    .iter()
                    .map(|(library, path)| ShelfLocation {
                        library_id: library.to_string(),
                        path: path.to_string(),
                    })
                    .collect(),
                exclude_patterns: Vec::new(),
            },
            filter: ShelfFilter::default(),
            display: DisplayValues::default(),
        };
        self.state.shelves.create(USER, &input).await?;
        Ok(())
    }

    /// The folders that Shelves name, as `library:path`, sorted.
    async fn locations(&self) -> TestResult<Vec<String>> {
        let mut places = self
            .state
            .shelves
            .list(USER, &[])
            .await?
            .into_iter()
            .flat_map(|shelf| shelf.scope.locations)
            .map(|location| format!("{}:{}", location.library_id, location.path))
            .collect::<Vec<_>>();
        places.sort();
        Ok(places)
    }

    /// The folder settings as `library:path=tile size`, sorted.
    async fn tiles(&self) -> TestResult<Vec<String>> {
        let mut rows = self
            .state
            .shelves
            .folder_settings(USER)
            .await?
            .into_iter()
            .map(|setting| {
                format!(
                    "{}:{}={}",
                    setting.library_id,
                    setting.path,
                    setting.display.wide.and_then(|set| set.tile_size).unwrap_or_default()
                )
            })
            .collect::<Vec<_>>();
        rows.sort();
        Ok(rows)
    }

    fn transfer(sources: &[(&str, &str, bool)], destination: serde_json::Value, conflict: &str) -> TestResult<models::EntryTransferRequest> {
        let sources = sources
            .iter()
            .map(|(library, path, folder)| json!({"libraryId": library, "path": path, "view": if *folder { "folder" } else { "file" }}))
            .collect::<Vec<_>>();
        Ok(serde_json::from_value(json!({"sources": sources, "destination": destination, "conflict": conflict}))?)
    }

    async fn finished(&self, operation: models::Operation) -> TestResult<models::Operation> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let operation = self.state.operations.get(&operation.id)?;
            if !matches!(operation.status, models::OperationStatus::Pending | models::OperationStatus::Running) {
                return Ok(operation);
            }
            assert!(tokio::time::Instant::now() < deadline, "the operation did not finish");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

#[tokio::test]
async fn mutation_observers_creating_parents_clears_the_settings_left_at_the_folders_it_makes_test() -> TestResult {
    let world = World::new().await?;
    // A folder that was removed earlier left its setting behind, in both Libraries that have this root.
    world.set_tile("test", "/a", 1).await?;
    world.set_tile("same", "/a", 1).await?;
    world.set_tile("test", "/elsewhere", 2).await?;
    world.locate(&[("test", "/a")]).await?;

    let body: models::CreateFolderRequest = serde_json::from_value(json!({"path": "/a/b/c", "createParents": true}))?;
    world.state.mutation.create_folder("test", &body).await?;

    assert!(world.root.join("a/b/c").is_dir());
    assert_eq!(
        world.tiles().await?,
        ["test:/elsewhere=2"],
        "the new folder at /a does not inherit what an old one had, in any view"
    );
    assert_eq!(world.locations().await?, ["test:/a"], "a Shelf that names the folder keeps naming it");
    Ok(())
}

#[tokio::test]
async fn mutation_observers_a_copy_over_a_file_clears_the_marks_and_settings_of_what_it_replaced_test() -> TestResult {
    let world = World::new().await?;
    world.write("test", "pack.zip", b"old")?;
    world.write("test", "new.zip", b"new")?;
    world.write("test", "other.zip", b"unrelated")?;
    for library in ["test", "same"] {
        world.rate(library, "/pack.zip").await?;
        world.set_tile(library, "/pack.zip", 4).await?;
    }
    world.rate("test", "/other.zip").await?;
    world.locate(&[("same", "/pack.zip")]).await?;

    let request = World::transfer(&[("test", "/new.zip", false)], json!({"libraryId": "test", "path": "/pack.zip"}), "overwrite")?;
    let operation = world.finished(world.state.operations.copy(&request).await?).await?;

    assert_eq!(operation.status, models::OperationStatus::Succeeded);
    assert_eq!(std::fs::read(world.root.join("pack.zip"))?, b"new");
    for library in ["test", "same"] {
        assert!(!world.rated(library, "/pack.zip").await?, "{library}: the marks belonged to the replaced contents");
    }
    assert!(world.rated("test", "/other.zip").await?);
    assert!(world.tiles().await?.is_empty(), "so did the folder settings at that path, in both views");
    assert_eq!(world.locations().await?, ["same:/pack.zip"], "a location is kept");
    Ok(())
}

#[tokio::test]
async fn mutation_observers_a_merge_carries_the_children_and_keeps_what_the_destination_has_test() -> TestResult {
    let world = World::new().await?;
    world.write("test", "src/a.jpg", b"a")?;
    world.write("test", "src/sub/b.jpg", b"b")?;
    world.write("test", "dst/keep.jpg", b"keep")?;
    for library in ["test", "same"] {
        for path in ["/src/a.jpg", "/src/sub/b.jpg", "/dst/keep.jpg"] {
            world.rate(library, path).await?;
        }
    }
    for (path, tile) in [("/src", 1), ("/src/sub", 2), ("/dst", 3)] {
        world.set_tile("test", path, tile).await?;
    }
    world.locate(&[("same", "/src/sub"), ("same", "/dst")]).await?;

    let request = World::transfer(&[("test", "/src", true)], json!({"libraryId": "test", "path": "/dst"}), "overwrite")?;
    let operation = world.finished(world.state.operations.move_entries(&request).await?).await?;

    assert_eq!(operation.status, models::OperationStatus::Succeeded);
    assert!(!world.root.join("src").exists());
    for library in ["test", "same"] {
        for path in ["/dst/a.jpg", "/dst/sub/b.jpg", "/dst/keep.jpg"] {
            assert!(world.rated(library, path).await?, "{library}:{path}");
        }
        assert!(!world.rated(library, "/src/a.jpg").await?);
    }
    assert_eq!(
        world.tiles().await?,
        ["test:/dst/sub=2", "test:/dst=3"],
        "a folder that is new at the destination brings its setting, and the destination folder keeps its own"
    );
    assert_eq!(world.locations().await?, ["same:/dst", "same:/dst/sub"], "the location of the folder that moved follows it");
    Ok(())
}

#[tokio::test]
async fn mutation_observers_renaming_a_folder_carries_everything_under_it_test() -> TestResult {
    let world = World::new().await?;
    world.write("test", "folder/a.jpg", b"a")?;
    world.write("test", "folder/deep/b.jpg", b"b")?;
    for library in ["test", "same"] {
        world.rate(library, "/folder/a.jpg").await?;
        world.rate(library, "/folder/deep/b.jpg").await?;
    }
    world.set_tile("test", "/folder", 1).await?;
    world.set_tile("same", "/folder/deep", 2).await?;
    world.locate(&[("test", "/folder"), ("same", "/folder/deep")]).await?;

    let request = World::transfer(&[("test", "/folder", true)], json!({"libraryId": "test", "path": "/renamed"}), "fail")?;
    let operation = world.state.operations.move_entries(&request).await?;

    assert_eq!(operation.status, models::OperationStatus::Succeeded, "one move within a Library is a rename");
    for library in ["test", "same"] {
        assert!(
            world.rated(library, "/renamed/a.jpg").await? && world.rated(library, "/renamed/deep/b.jpg").await?,
            "{library}"
        );
        assert!(!world.rated(library, "/folder/a.jpg").await?);
    }
    assert_eq!(world.tiles().await?, ["same:/renamed/deep=2", "test:/renamed=1"]);
    assert_eq!(world.locations().await?, ["same:/renamed/deep", "test:/renamed"]);
    Ok(())
}

#[tokio::test]
async fn mutation_observers_a_move_out_of_a_read_only_nested_library_forgets_what_it_held_and_keeps_its_locations_test() -> TestResult {
    let world = World::new().await?;
    world.write("test", "ro/dir/a.jpg", b"a")?;
    for (library, path) in [("test", "/ro/dir/a.jpg"), ("same", "/ro/dir/a.jpg"), ("ro", "/dir/a.jpg")] {
        world.rate(library, path).await?;
    }
    world.set_tile("ro", "/dir", 1).await?;
    world.locate(&[("ro", "/dir")]).await?;

    // The destination is outside the read-only Library, which only sees the source of the move.
    let request = World::transfer(&[("test", "/ro/dir", true)], json!({"libraryId": "test", "path": "/out"}), "fail")?;
    let operation = world.state.operations.move_entries(&request).await?;

    assert_eq!(operation.status, models::OperationStatus::Succeeded);
    assert!(world.root.join("out/a.jpg").is_file());
    assert!(
        world.rated("test", "/out/a.jpg").await? && world.rated("same", "/out/a.jpg").await?,
        "the Libraries that see both ends carry their marks"
    );
    assert!(!world.rated("ro", "/dir/a.jpg").await?, "the read-only Library treats the move as a deletion there");
    assert!(world.tiles().await?.is_empty());
    assert_eq!(
        world.locations().await?,
        ["ro:/dir"],
        "and keeps the Shelf location, which names nothing until something is there again"
    );
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn mutation_observers_a_partial_move_across_libraries_carries_what_moved_and_keeps_what_stayed_test() -> TestResult {
    let world = World::new().await?;
    world.write("test", "data/x.jpg", b"x")?;
    world.write("test", "data/y.jpg", b"y")?;
    // A symbolic link cannot be moved, so this entry fails and stays.
    std::os::unix::fs::symlink(world.root.join("data/y.jpg"), world.root.join("data/link"))?;
    world.write("other", "data/existing.jpg", b"existing")?;
    for library in ["test", "same"] {
        for path in ["/data/x.jpg", "/data/y.jpg"] {
            world.rate(library, path).await?;
        }
    }
    world.set_tile("test", "/data", 1).await?;
    world.locate(&[("same", "/data")]).await?;

    let request = World::transfer(&[("test", "/data", true)], json!({"libraryId": "other", "path": "/data"}), "overwrite")?;
    let operation = world.finished(world.state.operations.move_entries(&request).await?).await?;

    assert_eq!(operation.status, models::OperationStatus::Failed, "the link failed");
    assert_eq!(operation.failed_entries.len(), 1);
    assert!(world.other.join("data/x.jpg").is_file() && world.other.join("data/y.jpg").is_file());
    assert!(world.root.join("data").join("link").symlink_metadata().is_ok(), "what failed stays at the source");
    assert!(
        world.rated("other", "/data/x.jpg").await? && world.rated("other", "/data/y.jpg").await?,
        "the marks went with the files"
    );
    for library in ["test", "same"] {
        assert!(!world.rated(library, "/data/x.jpg").await?, "{library}: both views of the source lose them");
    }
    assert_eq!(world.tiles().await?, ["test:/data=1"], "a folder that did not leave keeps its settings");
    assert_eq!(world.locations().await?, ["same:/data"], "and the locations that name it");
    Ok(())
}

#[tokio::test]
async fn mutation_observers_a_deletion_reaches_every_library_that_sees_the_same_file_test() -> TestResult {
    let world = World::new().await?;
    world.write("test", "inner/z.jpg", b"z")?;
    world.write("test", "ro/q.jpg", b"q")?;
    world.write("test", "y.jpg", b"y")?;
    for (library, path) in [
        ("test", "/inner/z.jpg"),
        ("inner", "/z.jpg"),
        ("same", "/inner/z.jpg"),
        ("test", "/ro/q.jpg"),
        ("ro", "/q.jpg"),
        ("test", "/y.jpg"),
    ] {
        world.rate(library, path).await?;
    }

    for path in ["/inner/z.jpg", "/ro/q.jpg"] {
        let request: models::EntryDeleteRequest = serde_json::from_value(json!({"targets": [{"libraryId": "test", "path": path, "view": "file"}]}))?;
        let operation = world.state.operations.delete_entries(&request).await?;
        assert_eq!(operation.status, models::OperationStatus::Succeeded);
    }

    for (library, path) in [
        ("test", "/inner/z.jpg"),
        ("inner", "/z.jpg"),
        ("same", "/inner/z.jpg"),
        ("test", "/ro/q.jpg"),
        ("ro", "/q.jpg"),
    ] {
        assert!(
            !world.rated(library, path).await?,
            "{library}:{path}: the same file under another root loses its marks, even in a read-only Library"
        );
    }
    assert!(world.rated("test", "/y.jpg").await?);
    Ok(())
}
