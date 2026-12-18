//! That a caller of the engine alone resolves Library paths, refuses forbidden writes and reads the same listing, snapshot and timeline rows
//! that the daemon serves (Design §4.1).

use std::{collections::HashMap, io::Cursor, path::Path, time::Duration};

use omnius_core_base::error::OmniError as _;
use omnius_pxna_engine::{
    ErrorKind,
    service::{ConflictPolicy, Engine, EngineConfig, LibraryConfig, ListOptions, ListRequest, ListRequestOptions, Place, Scope, ScopeRequest, ScopeTimeline, TimelineAnchor},
};
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader};
use testresult::TestResult;

struct Tree {
    dir: tempfile::TempDir,
}

impl Tree {
    fn new() -> TestResult<Self> {
        let tree = Self { dir: tempfile::tempdir()? };
        std::fs::create_dir_all(tree.root().join("sub"))?;
        Ok(tree)
    }

    fn root(&self) -> std::path::PathBuf {
        self.dir.path().join("library")
    }

    fn library(id: &str, path: std::path::PathBuf, readonly: bool) -> LibraryConfig {
        LibraryConfig {
            id: id.to_string(),
            name: id.to_string(),
            path,
            readonly,
        }
    }

    /// `main` and `same` share the root, `inner` is rooted at its folder `sub`, and `ro` is read-only over the same root.
    async fn open(&self) -> TestResult<Engine> {
        Ok(Engine::open(EngineConfig {
            state_dir: self.dir.path().join("state"),
            libraries: vec![
                Self::library("main", self.root(), false),
                Self::library("same", self.root(), false),
                Self::library("inner", self.root().join("sub"), false),
                Self::library("ro", self.root(), true),
            ],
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

    fn write_7z(path: &Path, entries: &[(&str, &[u8])]) -> TestResult {
        let mut writer = ArchiveWriter::create(path)?;
        writer.push_archive_entries(
            entries.iter().map(|(name, _)| ArchiveEntry::new_file(name)).collect(),
            entries.iter().map(|(_, bytes)| SourceReader::new(Cursor::new(bytes.to_vec()))).collect(),
        )?;
        writer.finish()?;
        Ok(())
    }
}

// omnius-lint:allow(free-fn) build the listing request and read it back for the tests of this file
fn recursive(library: &str, inside_archives: bool) -> ListRequest {
    ListRequest {
        scope: ScopeRequest {
            locations: vec![Place::new(library, "/")],
            exclude_patterns: None,
            recursive: Some(true),
            inside_archives: Some(inside_archives),
        },
        filter: None,
        options: Some(ListRequestOptions::default()),
        sort: Some("name".to_string()),
        order: None,
        page: None,
    }
}

// omnius-lint:allow(free-fn) build the listing request and read it back for the tests of this file
async fn listed(engine: &Engine, request: &ListRequest) -> TestResult<(Vec<String>, String)> {
    let options = ListOptions::from_entries(request)?;
    let scope = Scope::from_request(&request.scope, &engine.conf.libraries)?;
    let listing = engine.library.list_entries(&scope, &HashMap::new(), &options).await?;
    Ok((listing.entries.iter().map(|entry| entry.entry.path.clone()).collect(), listing.snapshot))
}

#[tokio::test]
async fn architecture_library_protected_destinations_and_a_read_only_library_refuse_writes_test() -> TestResult {
    let tree = Tree::new()?;
    let engine = tree.open().await?;
    std::fs::write(tree.root().join("file.txt"), b"x")?;

    for path in ["/", "/../escape.txt", "/sub/../../escape.txt"] {
        let refused = engine.mutation.write("main", path, b"x", ConflictPolicy::Overwrite).await;
        assert!(refused.is_err(), "{path} is outside what a write may change");
    }
    assert!(!tree.dir.path().join("escape.txt").exists());

    let readonly = engine.mutation.write("ro", "/new.txt", b"x", ConflictPolicy::Fail).await.unwrap_err();
    assert_eq!(readonly.kind(), &ErrorKind::ReadOnly);
    assert!(!tree.root().join("new.txt").exists());

    let conflict = engine.mutation.write("main", "/file.txt", b"y", ConflictPolicy::Fail).await.unwrap_err();
    assert_eq!(conflict.kind(), &ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(tree.root().join("file.txt"))?, b"x", "a refused write leaves the file");
    Ok(())
}

#[tokio::test]
async fn architecture_library_aliases_nested_roots_and_snapshots_follow_one_tree_test() -> TestResult {
    let tree = Tree::new()?;
    std::fs::write(tree.root().join("b.txt"), b"b")?;
    std::fs::write(tree.root().join("a.txt"), b"a")?;
    std::fs::write(tree.root().join("sub/c.txt"), b"c")?;
    let engine = tree.open().await?;

    let (main, first) = listed(&engine, &recursive("main", false)).await?;
    assert_eq!(main, ["/a.txt", "/b.txt", "/sub/c.txt"].map(String::from), "entries come in name order");
    let (same, _) = listed(&engine, &recursive("same", false)).await?;
    assert_eq!(same, main, "two Libraries over one root list the same paths");
    let (inner, _) = listed(&engine, &recursive("inner", false)).await?;
    assert_eq!(inner, ["/c.txt"].map(String::from), "a nested root lists from its own folder");
    let (_, repeated) = listed(&engine, &recursive("main", false)).await?;
    assert_eq!(repeated, first, "an unchanged tree keeps its snapshot");

    // A write through one Library is seen in every view of the tree and replaces the snapshot, which an unrelated Library keeps.
    engine.mutation.write("inner", "/d.txt", b"d", ConflictPolicy::Fail).await?;
    let (after_main, changed) = listed(&engine, &recursive("main", false)).await?;
    assert!(after_main.contains(&"/sub/d.txt".to_string()), "{after_main:?}");
    assert_ne!(changed, first);
    let (after_same, _) = listed(&engine, &recursive("same", false)).await?;
    assert_eq!(after_same, after_main);
    Ok(())
}

#[tokio::test]
async fn architecture_library_nested_archives_and_the_timeline_rows_match_the_listing_test() -> TestResult {
    let tree = Tree::new()?;
    let root = tree.root();
    Tree::write_7z(&root.join("inner.7z"), &[("x.png", b"inner pixel")])?;
    Tree::write_7z(&root.join("outer.7z"), &[("y.png", b"pixel"), ("inner.7z", &std::fs::read(root.join("inner.7z"))?)])?;
    std::fs::write(root.join("plain.png"), b"plain")?;
    std::fs::write(root.join("note.txt"), b"note")?;
    let engine = tree.open().await?;

    engine.timeline.scan("main")?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let status = engine.timeline.status("main").await?;
        if !status.running && status.completed_at.is_some() {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "the scan did not finish");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    let (without, _) = listed(&engine, &recursive("main", false)).await?;
    assert!(
        without.contains(&"/outer.7z".to_string()) && !without.iter().any(|path| path.starts_with("/outer.7z/")),
        "{without:?}"
    );
    let (inside, _) = listed(&engine, &recursive("main", true)).await?;
    for expected in ["/outer.7z/y.png", "/outer.7z/inner.7z/x.png"] {
        assert!(inside.contains(&expected.to_string()), "{expected} is read through nested archives: {inside:?}");
    }

    let request = recursive("main", true);
    let options = ListOptions::from_entries(&request)?;
    let scope = Scope::from_request(&request.scope, &engine.conf.libraries)?;
    let page = ScopeTimeline::new(&engine.library, &engine.timeline)
        .page(&scope, &HashMap::new(), &options, &TimelineAnchor::Newest, 100)
        .await?;
    let mut timeline = page.entries.iter().map(|matched| matched.entry.path.clone()).collect::<Vec<_>>();
    timeline.sort();
    let mut images = inside.iter().filter(|path| path.ends_with(".png")).cloned().collect::<Vec<_>>();
    images.sort();
    assert_eq!(timeline, images, "the timeline holds the image rows that the listing names");
    Ok(())
}

#[tokio::test]
async fn architecture_library_an_engine_refuses_an_invalid_or_duplicate_library_id_test() -> TestResult {
    for (ids, what) in [(vec!["main", "main"], "duplicate"), (vec!["bad/id"], "invalid"), (vec![".."], "dot segment")] {
        let tree = Tree::new()?;
        let mut conf = EngineConfig {
            state_dir: tree.dir.path().join("state"),
            libraries: Vec::new(),
            archive: Default::default(),
            thumbnail: Default::default(),
            scheduler: Default::default(),
            media: Default::default(),
            video: Default::default(),
            listing: Default::default(),
            timeline: Default::default(),
        };
        conf.libraries = ids.iter().map(|id| Tree::library(id, tree.root(), false)).collect();
        assert!(Engine::open(conf).await.is_err(), "a {what} id is refused");
    }
    Ok(())
}
