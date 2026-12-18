//! That an upload session of the engine alone rejects a misplaced chunk, resumes where it stopped, publishes once and leaves no staging after an abort
//! (Design §4.1).

use omnius_core_base::error::OmniError as _;
use omnius_pxna_engine::{
    ErrorKind,
    service::{ConflictPolicy, Engine, EngineConfig, LibraryConfig, UploadRequest, UploadStatus},
};
use testresult::TestResult;

struct Tree {
    dir: tempfile::TempDir,
}

impl Tree {
    fn new() -> TestResult<Self> {
        let tree = Self { dir: tempfile::tempdir()? };
        std::fs::create_dir_all(tree.root())?;
        Ok(tree)
    }

    fn root(&self) -> std::path::PathBuf {
        self.dir.path().join("library")
    }

    async fn open(&self) -> TestResult<Engine> {
        Ok(Engine::open(EngineConfig {
            state_dir: self.dir.path().join("state"),
            libraries: vec![LibraryConfig {
                id: "main".to_string(),
                name: "Main".to_string(),
                path: self.root(),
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

    /// The names under the Library root, staging files included.
    fn names(&self) -> TestResult<Vec<String>> {
        let mut names = std::fs::read_dir(self.root())?
            .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        names.sort();
        Ok(names)
    }
}

// omnius-lint:allow(free-fn) build the upload request shared by the tests of this file
fn request(path: &str, size: u64) -> UploadRequest {
    UploadRequest {
        path: path.to_string(),
        size,
        conflict: ConflictPolicy::Fail,
    }
}

#[tokio::test]
async fn architecture_session_an_upload_rejects_a_wrong_offset_resumes_and_publishes_exactly_once_test() -> TestResult {
    let tree = Tree::new()?;
    let engine = tree.open().await?;
    let upload = engine.uploads.create("main", &request("/file.bin", 4)).await?;
    assert_eq!(upload.status, UploadStatus::Active);

    let skipped = engine.uploads.write("main", &upload.id, 2, b"cd").await.unwrap_err();
    assert_eq!(skipped.kind(), &ErrorKind::AlreadyExists, "a chunk past the stored size is refused");
    let too_long = engine.uploads.write("main", &upload.id, 0, b"abcde").await.unwrap_err();
    assert_eq!(too_long.kind(), &ErrorKind::InvalidInput, "a chunk past the declared size is refused");
    assert!(engine.uploads.commit("main", &upload.id).await.is_err(), "an incomplete upload does not publish");
    assert!(!tree.root().join("file.bin").exists());

    engine.uploads.write("main", &upload.id, 0, b"ab").await?;
    let resumed = engine.uploads.get("main", &upload.id).await?;
    assert_eq!(resumed.committed_size, 2, "the caller learns where to resume");
    engine.uploads.write("main", &upload.id, resumed.committed_size, b"cd").await?;
    let entry = engine.uploads.commit("main", &upload.id).await?;
    assert_eq!(entry.path, "/file.bin");
    assert_eq!(std::fs::read(tree.root().join("file.bin"))?, b"abcd");

    assert!(engine.uploads.commit("main", &upload.id).await.is_err(), "the same upload publishes once");
    assert_eq!(tree.names()?, ["file.bin"], "one file stands there and no staging remains");
    Ok(())
}

#[tokio::test]
async fn architecture_session_an_aborted_upload_removes_its_staging_and_refuses_later_writes_test() -> TestResult {
    let tree = Tree::new()?;
    let engine = tree.open().await?;
    let upload = engine.uploads.create("main", &request("/gone.bin", 4)).await?;
    engine.uploads.write("main", &upload.id, 0, b"ab").await?;
    assert!(tree.names()?.iter().any(|name| name.starts_with(".pxna-tmp-")), "the chunks wait in a staging file");

    engine.uploads.abort("main", &upload.id).await?;
    assert_eq!(engine.uploads.get("main", &upload.id).await?.status, UploadStatus::Aborted);
    assert!(engine.uploads.write("main", &upload.id, 2, b"cd").await.is_err());
    assert!(engine.uploads.commit("main", &upload.id).await.is_err());
    assert_eq!(tree.names()?, Vec::<String>::new(), "the staging is removed and nothing is published");
    Ok(())
}
