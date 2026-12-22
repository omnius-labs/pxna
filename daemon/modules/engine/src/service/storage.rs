mod probe;
mod transfer;
pub use probe::*;
use std::{path::Path, pin::Pin, sync::Arc};
pub use transfer::*;

use futures::{Stream, StreamExt as _};
use tokio::io::AsyncReadExt as _;
use tokio_util::bytes::Bytes;

use crate::{
    core::nfs::{FileStorageDriver, FileStorageLocal, is_cross_device},
    core::work::WorkClass,
    prelude::*,
};

// storage の primitive は engine の公開 API に現れるため、service 層から名前を出す。
pub use crate::core::nfs::{
    ArchiveBlockGroup, ArchiveIdentity, ArchiveOptions, ArchiveRuntime, CACHE_FORMAT_VERSION, ConflictPolicy, EntryCacheKey, ExtractionCache, FileStorageArchive, MaterializedFile,
    OpenedFile, Publish, SourceFingerprint, StagingFile, ZipLegacyEncoding,
};

pub(crate) use crate::core::nfs::FileStorageLocal as LocalStorageDriver;

const COPY_CHUNK_BYTES: usize = 64 * 1024;

/// 一度解決した namespace と entry の位置。archive の driver と lease を要求の間保持する。
#[derive(Clone)]
pub struct ResolvedStoragePath {
    driver: Arc<dyn FileStorageDriver>,
    path: NestedPathBuf,
    inner: String,
    archive_identity: Option<ArchiveIdentity>,
}

impl ResolvedStoragePath {
    pub fn path(&self) -> &NestedPath {
        &self.path
    }

    /// 解決済みの archive namespace の identity。local の path では持たない。
    pub fn archive_identity(&self) -> Option<ArchiveIdentity> {
        self.archive_identity
    }

    /// 同じ namespace の別の entry を指す。archive 境界は変更しない。
    pub fn at(&self, inner: &str) -> Result<Self> {
        let path = NestedPathBuf::compose(&self.path.outer_segments(), inner)?;
        let inner = path.iter().last().unwrap_or_default().to_string();
        Ok(Self {
            driver: self.driver.clone(),
            path,
            inner,
            archive_identity: self.archive_identity,
        })
    }

    pub fn entry_cache_key(&self) -> Option<EntryCacheKey> {
        self.archive_identity.map(|identity| EntryCacheKey::new(&identity, &self.inner))
    }

    pub async fn get_entry(&self, class: WorkClass) -> Result<NestedFsEntry> {
        let entry = self.driver.get_entry(&self.inner, class).await?;
        Ok(NestedFsEntry {
            path: NestedPathBuf::compose(&self.path.outer_segments(), &entry.path)?,
            meta: entry.meta,
            detail: entry.detail,
        })
    }

    pub async fn get_listing_entry(&self, class: WorkClass) -> Result<NestedFsEntry> {
        let entry = self.driver.get_listing_entry(&self.inner, class).await?;
        Ok(NestedFsEntry {
            path: NestedPathBuf::compose(&self.path.outer_segments(), &entry.path)?,
            meta: entry.meta,
            detail: entry.detail,
        })
    }

    pub async fn find_entry_summaries(&self, class: WorkClass) -> Result<NestedFsEntrySummaryStream> {
        let outer = self.path.outer_segments();
        let stream = self.driver.find_entry_summaries(&self.inner, class).await?;
        Ok(Box::pin(stream.map(move |entry| {
            let entry = entry?;
            Ok(NestedFsEntrySummary {
                path: NestedPathBuf::compose(&outer, &entry.path)?,
                kind: entry.kind,
                archive: entry.archive,
            })
        })))
    }

    pub async fn find_entries(&self, recursive: bool, class: WorkClass) -> Result<NestedFsEntryStream> {
        let outer = self.path.outer_segments();
        let stream = self.driver.find_entries(&self.inner, recursive, class).await?;
        Ok(Box::pin(stream.map(move |entry| {
            let entry = entry?;
            Ok(NestedFsEntry {
                path: NestedPathBuf::compose(&outer, &entry.path)?,
                meta: entry.meta,
                detail: entry.detail,
            })
        })))
    }

    pub async fn materialize_file(&self, class: WorkClass) -> Result<MaterializedFile> {
        self.driver.materialize_file(&self.inner, class).await
    }
    pub async fn open_file(&self, class: WorkClass) -> Result<OpenedFile> {
        self.driver.open_file(&self.inner, class).await
    }
}

/// `NestedPath` を解決した結果として上位層へ返す entry。
///
/// driver が返す `FsEntry` の `path` は bind 済み namespace 内の path であり、そのままでは
/// 外側の segment を持たない。両者を型で分けることで、driver 内 path を上位層へ漏らす取り違えを
/// コンパイル時に止める。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NestedFsEntry {
    pub path: NestedPathBuf,
    pub meta: FsMetadata,
    pub detail: FsEntryDetail,
}

/// 解決済み namespace の軽量な列挙結果。属性の有無を FsMetadata の仮値で表さない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NestedFsEntrySummary {
    pub path: NestedPathBuf,
    pub kind: FsEntryKind,
    pub archive: bool,
}

pub type NestedFsEntrySummaryStream = Pin<Box<dyn Stream<Item = Result<NestedFsEntrySummary>> + Send + 'static>>;

pub type NestedFsEntryStream = Pin<Box<dyn Stream<Item = Result<NestedFsEntry>> + Send + 'static>>;

/// engine 内で `NestedPath` を知る唯一の storage component。
///
/// 外側の local path から内側へ順番に driver を構築し、最終 segment を driver-local な `&str`
/// として渡す。ツリー走査、entry ごとの conflict 適用、進捗報告、キャンセルは持たない。
pub struct StorageService {
    local: Arc<FileStorageLocal>,
    archive: Arc<ArchiveRuntime>,
}

impl StorageService {
    pub(crate) fn new(local: Arc<FileStorageLocal>, archive: Arc<ArchiveRuntime>) -> Self {
        Self { local, archive }
    }

    // ---- 読み取り ----

    pub async fn get_entry(&self, path: &NestedPath, class: WorkClass) -> Result<NestedFsEntry> {
        self.resolve_entry(path, class).await?.get_entry(class).await
    }

    pub async fn find_entries(&self, path: &NestedPath, recursive: bool, class: WorkClass) -> Result<NestedFsEntryStream> {
        self.resolve_entry(path, class).await?.find_entries(recursive, class).await
    }

    pub async fn exists_file(&self, path: &NestedPath, class: WorkClass) -> Result<bool> {
        let ResolvedStoragePath { driver, inner, .. } = self.resolve_entry(path, class).await?;
        driver.exists_file(&inner, class).await
    }

    pub async fn exists_dir(&self, path: &NestedPath, class: WorkClass) -> Result<bool> {
        let ResolvedStoragePath { driver, inner, .. } = self.resolve_entry(path, class).await?;
        driver.exists_dir(&inner, class).await
    }

    /// archive 内の entry を指す `EntryCacheKey` を返す。archive を含まない local の path には `None` を返す。
    ///
    /// archive は開かず、最外の local file の fingerprint と、入れ子の archive の path だけから導く。
    /// 最外の file が変われば、内側のすべての entry のキーが変わる（[`ArchiveIdentity`] の定義）。
    pub async fn entry_cache_key(&self, path: &NestedPath) -> Result<Option<EntryCacheKey>> {
        let segments = path.iter().collect::<Vec<_>>();
        let Some((last, outer)) = segments.split_last() else {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message("empty nested path"));
        };
        let Some((local_path, inner_archives)) = outer.split_first() else {
            return Ok(None);
        };

        let fingerprint = SourceFingerprint::read(Path::new(local_path)).await?;
        let mut identity = ArchiveIdentity::from_local(local_path, &fingerprint);
        for inner in inner_archives {
            identity = ArchiveIdentity::from_parent(&identity, inner);
        }
        Ok(Some(EntryCacheKey::new(&identity, last)))
    }

    pub async fn materialize_file(&self, path: &NestedPath, class: WorkClass) -> Result<MaterializedFile> {
        let ResolvedStoragePath { driver, inner, .. } = self.resolve_entry(path, class).await?;
        driver.materialize_file(&inner, class).await
    }

    pub async fn open_file(&self, path: &NestedPath, class: WorkClass) -> Result<OpenedFile> {
        let ResolvedStoragePath { driver, inner, .. } = self.resolve_entry(path, class).await?;
        driver.open_file(&inner, class).await
    }

    pub async fn read_file(&self, path: &NestedPath, offset: u64, limit: u64, class: WorkClass) -> Result<Bytes> {
        let ResolvedStoragePath { driver, inner, .. } = self.resolve_entry(path, class).await?;
        driver.read_file(&inner, offset, limit, class).await
    }

    // ---- 書き込み ----

    pub(crate) async fn create_staging(&self, dst_dir: &NestedPath) -> Result<StagingFile> {
        let (driver, inner) = self.resolve_writable(dst_dir)?;
        driver.create_staging(inner).await
    }

    pub(crate) async fn make_dir(&self, path: &NestedPath) -> Result<()> {
        let (driver, inner) = self.resolve_writable(path)?;
        driver.make_dir(inner).await
    }

    pub(crate) async fn remove_file(&self, path: &NestedPath) -> Result<()> {
        let (driver, inner) = self.resolve_writable(path)?;
        driver.remove_file(inner).await
    }

    pub(crate) async fn remove_dir(&self, path: &NestedPath) -> Result<()> {
        let (driver, inner) = self.resolve_writable(path)?;
        driver.remove_dir(inner).await
    }

    pub(crate) async fn rename(&self, src: &NestedPath, dst: &NestedPath, conflict: ConflictPolicy) -> Result<Publish> {
        let (driver, src_inner) = self.resolve_writable(src)?;
        let (_, dst_inner) = self.resolve_writable(dst)?;
        driver.rename(src_inner, dst_inner, conflict).await
    }

    /// destination directory に残った孤児 staging を回収する。
    ///
    /// 1 file ごとではなく、Operation が directory ごとに 1 回だけ呼ぶ。
    pub(crate) async fn sweep_staging(&self, dir: &NestedPath) -> Result<u64> {
        let (_, inner) = self.resolve_writable(dir)?;
        self.local.sweep_staging(inner).await
    }

    // ---- 合成 ----

    /// Copies one file into a staging file next to `dst`, with its contents and `modified`, without publishing it.
    ///
    /// The source can be local or inside an archive. The copy can be cancelled, and dropping the staging file removes it.
    /// The caller publishes it with `StagingFile::publish` at the driver-local path of `dst`.
    pub(crate) async fn stage_copy(&self, src: &NestedPath, dst: &NestedPath) -> Result<StagingFile> {
        let ResolvedStoragePath {
            driver: src_driver,
            inner: src_inner,
            ..
        } = self.resolve_entry(src, WorkClass::Foreground).await?;
        let (dst_driver, _) = self.resolve_writable(dst)?;
        let dst_dir = dst
            .parent()
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_internal_message(format!("destination has no parent directory: {dst}")))?;

        let modified = src_driver.get_entry(&src_inner, WorkClass::Foreground).await?.meta.modified;
        let mut opened = src_driver.open_file(&src_inner, WorkClass::Foreground).await?;

        let mut staging = dst_driver.create_staging(&dst_dir).await?;
        let mut buf = vec![0u8; COPY_CHUNK_BYTES];
        loop {
            let read = opened.read(&mut buf).await?;
            if read == 0 {
                break;
            }
            staging.write_all(&buf[..read]).await?;
        }

        if let Some(modified) = modified {
            staging.set_modified(modified).await?;
        }
        Ok(staging)
    }

    /// Stages the copy for a move across filesystems. Committing it publishes the destination and removes the source.
    pub(crate) async fn stage_move(&self, src: &NestedPath, dst: &NestedPath) -> Result<PreparedMove> {
        let (_, src_inner) = self.resolve_writable(src)?;
        let (_, dst_inner) = self.resolve_writable(dst)?;
        let staging = self.stage_copy(src, dst).await?;
        Ok(PreparedMove {
            staging,
            src: src_inner.to_string(),
            dst: dst_inner.to_string(),
            driver: self.local.clone(),
        })
    }

    /// Whether an error from `rename` means the source and destination are on different filesystems.
    /// The caller can then stage the copy with `stage_move` without holding its own lock.
    pub fn is_cross_device(error: &Error) -> bool {
        is_cross_device(error)
    }

    // ---- 解決 ----

    /// `NestedPath` を driver と driver-local な path へ落とす。
    ///
    /// 外側の segment から順に archive を開く。最外の identity は local file の path と fingerprint から、
    /// 内側の identity は親の identity と内側 path から導く。中間 archive の `MaterializedFile` は
    /// 次の driver が保持するため、利用中に消えない。
    pub async fn resolve_entry(&self, path: &NestedPath, class: WorkClass) -> Result<ResolvedStoragePath> {
        let segments = path.iter().collect::<Vec<_>>();
        let Some((last, outer)) = segments.split_last() else {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message("empty nested path"));
        };
        let Some((local_path, inner_archives)) = outer.split_first() else {
            return Ok(ResolvedStoragePath {
                driver: self.local.clone(),
                path: path.to_nested_path_buf(),
                inner: last.to_string(),
                archive_identity: None,
            });
        };

        let max_nested_depth = self.archive.options().max_nested_depth;
        if outer.len() > max_nested_depth {
            return Err(Error::new(ErrorKind::LimitExceeded).with_internal_message(format!("archive nesting exceeds {max_nested_depth}: {path}")));
        }

        let mut driver = self.open_archive(local_path, class).await?;
        let mut identity = driver.identity();
        for inner in inner_archives {
            let source = driver.materialize_file(inner, class).await?;
            identity = ArchiveIdentity::from_parent(&identity, inner);
            driver = FileStorageArchive::open(source, inner, identity, self.archive.clone(), class)
                .await
                .map_err(|error| Self::archive_open_error(error, inner))?;
        }

        Ok(ResolvedStoragePath {
            driver: Arc::new(driver),
            path: path.to_nested_path_buf(),
            inner: last.to_string(),
            archive_identity: Some(identity),
        })
    }

    /// 最外の local の archive を開く。返す driver は、extract の前に source の fingerprint を照合する。
    pub async fn open_archive(&self, local_path: &str, class: WorkClass) -> Result<FileStorageArchive> {
        let source_entry = self.local.get_entry(local_path, class).await?;
        if !source_entry.is_file() {
            return Err(Error::new(ErrorKind::UnsupportedType).with_internal_message(format!("not an archive file: {local_path}")));
        }
        let fingerprint = SourceFingerprint::read(Path::new(local_path)).await?;
        let identity = ArchiveIdentity::from_local(local_path, &fingerprint);
        let source = self.local.materialize_file(local_path, class).await?;
        Ok(FileStorageArchive::open(source, local_path, identity, self.archive.clone(), class)
            .await
            .map_err(|error| Self::archive_open_error(error, local_path))?
            .verify_source(fingerprint))
    }

    pub fn archive_options(&self) -> &ArchiveOptions {
        self.archive.options()
    }

    /// archive として開けなかった segment を message に含める。
    fn archive_open_error(error: Error, segment: &str) -> Error {
        let message = format!("cannot open as archive: {segment}: {}", error.message().unwrap_or_default());
        let kind = error.kind().clone();
        Error::from_error(error, kind).with_internal_message(message)
    }

    /// 変更系のための解決。archive の内側は書き込めない。
    fn resolve_writable<'a>(&'a self, path: &'a NestedPath) -> Result<(&'a dyn FileStorageDriver, &'a str)> {
        if path.rank() != 0 {
            return Err(Error::new(ErrorKind::ReadOnly).with_internal_message(format!("path is inside an archive: {path}")));
        }
        Ok((self.local.as_ref(), path.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use omnius_core_base::{
        clock::ClockUtc,
        tsid::{TsidProvider, TsidProviderImpl},
    };
    use rand::{SeedableRng as _, rngs::ChaCha20Rng};
    use testresult::TestResult;

    use super::*;
    use crate::core::work::WorkBudget;

    /// Turns a wait that would never end into a failure of the test.
    const HANG: std::time::Duration = std::time::Duration::from_secs(30);

    fn service_with(budget: Arc<WorkBudget>, runtime: ArchiveRuntime) -> StorageService {
        let tsid_provider: Arc<Mutex<dyn TsidProvider + Send + Sync>> = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16)));
        StorageService::new(Arc::new(FileStorageLocal::new(tsid_provider, budget)), Arc::new(runtime))
    }

    fn service() -> StorageService {
        let budget = Arc::new(WorkBudget::default());
        let runtime = ArchiveRuntime::new(ArchiveOptions::default(), budget.clone()).unwrap();
        service_with(budget, runtime)
    }

    async fn cached_service(cache_dir: &Path) -> TestResult<StorageService> {
        let budget = Arc::new(WorkBudget::default());
        let runtime = ArchiveRuntime::open(ArchiveOptions::default(), cache_dir, budget.clone()).await?;
        Ok(service_with(budget, runtime))
    }

    fn nested(path: &Path) -> NestedPathBuf {
        NestedPathBuf::try_from(path).unwrap()
    }

    #[tokio::test]
    async fn get_entry_returns_the_nested_path() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("a.txt");
        tokio::fs::write(&file, b"hello").await?;

        let service = service();
        let entry = service.get_entry(&nested(&file), WorkClass::Foreground).await?;
        assert_eq!(entry.path, nested(&file));
        assert_eq!(entry.meta.len, 5);

        Ok(())
    }

    #[tokio::test]
    async fn a_staged_copy_publishes_the_content_and_keeps_the_source() -> TestResult {
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("a.txt");
        let dst = dir.path().join("b.txt");
        tokio::fs::write(&src, b"hello").await?;

        let staging = service().stage_copy(&nested(&src), &nested(&dst)).await?;
        assert!(!dst.exists(), "the destination appears only when the copy is published");
        staging.publish(dst.to_str().unwrap(), ConflictPolicy::Fail).await?;
        assert_eq!(tokio::fs::read(&dst).await?, b"hello");
        assert_eq!(tokio::fs::read(&src).await?, b"hello");
        assert_eq!(std::fs::metadata(&dst)?.modified()?, std::fs::metadata(&src)?.modified()?);
        Ok(())
    }

    /// A move across filesystems commits through `stage_move`. Removing the source fails here because its folder is read-only.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_move_that_cannot_remove_its_source_reports_the_actual_destination() -> TestResult {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir()?;
        let locked = dir.path().join("locked");
        let out = dir.path().join("out");
        std::fs::create_dir(&locked)?;
        std::fs::create_dir(&out)?;
        let src = locked.join("a.txt");
        let dst = out.join("a.txt");
        tokio::fs::write(&src, b"source").await?;
        tokio::fs::write(&dst, b"existing").await?;
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555))?;

        let service = service();
        let prepared = service.stage_move(&nested(&src), &nested(&dst)).await;
        let outcome = match prepared {
            Ok(prepared) => prepared.commit(ConflictPolicy::Rename).await,
            Err(error) => Err(error),
        };
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755))?;
        let outcome = outcome?;

        let renamed = out.join("a (1).txt");
        assert_eq!(
            outcome.publish,
            Publish::Published {
                dst: renamed.to_str().unwrap().to_string(),
                replaced: false
            },
            "the actual destination after the conflict is kept"
        );
        assert!(outcome.source_removal.is_err());
        assert_eq!(tokio::fs::read(&src).await?, b"source", "the source remains");
        assert_eq!(tokio::fs::read(&renamed).await?, b"source");
        assert_eq!(tokio::fs::read(&dst).await?, b"existing");

        Ok(())
    }

    #[tokio::test]
    async fn a_committed_move_removes_its_source_unless_it_is_skipped() -> TestResult {
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("a.txt");
        let dst = dir.path().join("b.txt");
        tokio::fs::write(&src, b"source").await?;
        tokio::fs::write(&dst, b"existing").await?;

        let service = service();
        let outcome = service.stage_move(&nested(&src), &nested(&dst)).await?.commit(ConflictPolicy::Overwrite).await?;
        assert_eq!(
            outcome.publish,
            Publish::Published {
                dst: dst.to_str().unwrap().to_string(),
                replaced: true
            }
        );
        assert!(outcome.source_removal.is_ok());
        assert!(!src.exists());
        assert_eq!(tokio::fs::read(&dst).await?, b"source");

        let skipped = dir.path().join("c.txt");
        tokio::fs::write(&skipped, b"skipped").await?;
        let outcome = service.stage_move(&nested(&skipped), &nested(&dst)).await?.commit(ConflictPolicy::Skip).await?;
        assert_eq!(outcome.publish, Publish::Skipped);
        assert_eq!(tokio::fs::read(&skipped).await?, b"skipped", "a skipped move keeps its source");

        Ok(())
    }

    #[tokio::test]
    async fn a_path_inside_an_archive_is_read_only() -> TestResult {
        let dir = tempfile::tempdir()?;
        let mut path = nested(&dir.path().join("a.zip"));
        path.push_str("inner.txt")?;

        let service = service();

        let e = service.get_entry(&path, WorkClass::Foreground).await.unwrap_err();
        assert_eq!(*e.kind(), ErrorKind::NotFound, "inside a missing archive");

        let e = service.make_dir(&path).await.unwrap_err();
        assert_eq!(*e.kind(), ErrorKind::ReadOnly, "a change inside an archive");

        Ok(())
    }

    fn write_7z(path: &Path, entries: &[(&str, &[u8])]) -> TestResult {
        let mut writer = sevenz_rust2::ArchiveWriter::create(path)?;
        for (name, content) in entries {
            writer.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(std::io::Cursor::new(content.to_vec())))?;
        }
        writer.finish()?;
        Ok(())
    }

    #[tokio::test]
    async fn resolved_paths_of_one_archive_share_its_driver() -> TestResult {
        let dir = tempfile::tempdir()?;
        let archive = dir.path().join("a.7z");
        write_7z(&archive, &[("x.txt", b"one"), ("dir/y.txt", b"two")])?;
        let service = service();
        let mut root = nested(&archive);
        root.push_archive_root()?;
        let namespace = service.resolve_entry(&root, WorkClass::Foreground).await?;
        let x = namespace.at("x.txt")?;
        let y = namespace.at("dir/y.txt")?;
        assert!(Arc::ptr_eq(&x.driver, &y.driver));
        let x_entry = x.get_entry(WorkClass::Foreground).await?;
        assert_eq!(x_entry.path, x.path);
        assert_eq!(x.entry_cache_key(), service.entry_cache_key(x.path()).await?);
        assert_ne!(x.entry_cache_key(), y.entry_cache_key());
        let mut file = y.open_file(WorkClass::Foreground).await?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).await?;
        assert_eq!(bytes, b"two");
        let mut entries = namespace.find_entries(true, WorkClass::Foreground).await?;
        while let Some(entry) = entries.next().await {
            assert_eq!(entry?.path.outer_segments(), root.outer_segments());
        }
        Ok(())
    }

    #[tokio::test]
    async fn an_inner_entry_stays_cached_when_its_archive_is_extracted_again() -> TestResult {
        let dir = tempfile::tempdir()?;
        let inner = dir.path().join("inner.7z");
        write_7z(&inner, &[("x.png", b"pixel")])?;
        let outer = dir.path().join("outer.7z");
        write_7z(&outer, &[("inner.7z", &std::fs::read(&inner)?)])?;

        let cache_dir = dir.path().join("cache");
        let service = cached_service(&cache_dir).await?;
        let mut path = nested(&outer);
        path.push_str("inner.7z")?;
        path.push_str("x.png")?;
        let extracted = service.materialize_file(&path, WorkClass::Foreground).await?;
        assert_eq!(std::fs::read(extracted.path())?, b"pixel");

        // Only the cache can return this content.
        std::fs::write(extracted.path(), b"cache")?;
        drop(extracted);
        let fingerprint = SourceFingerprint::read(&outer).await?;
        let key = EntryCacheKey::new(&ArchiveIdentity::from_local(outer.to_str().unwrap(), &fingerprint), "inner.7z").to_hex();
        std::fs::remove_file(cache_dir.join("files").join(&key[..2]).join(&key))?;

        let cached = service.materialize_file(&path, WorkClass::Foreground).await?;
        assert_eq!(std::fs::read(cached.path())?, b"cache");
        Ok(())
    }

    #[tokio::test]
    async fn lists_the_root_of_an_archive() -> TestResult {
        let dir = tempfile::tempdir()?;
        let archive = dir.path().join("a.7z");
        write_7z(&archive, &[("dir/x.txt", b"x"), ("y.txt", b"y")])?;
        let service = cached_service(&dir.path().join("cache")).await?;

        let mut root = nested(&archive);
        root.push_archive_root()?;
        let entries = service.find_entries(&root, false, WorkClass::Foreground).await?.collect::<Vec<_>>().await;
        let paths = entries
            .into_iter()
            .map(|entry| entry.map(|entry| entry.path.iter().last().unwrap_or_default().to_string()))
            .collect::<Result<Vec<_>>>()?;
        assert_eq!(paths, ["dir", "y.txt"]);
        Ok(())
    }

    #[tokio::test]
    async fn an_extraction_takes_the_class_of_the_caller() -> TestResult {
        let dir = tempfile::tempdir()?;
        let archive = dir.path().join("a.7z");
        write_7z(&archive, &[("x.txt", b"x")])?;
        let budget = Arc::new(WorkBudget::default());
        // Without an extraction cache, each request decodes the block.
        let service = service_with(budget.clone(), ArchiveRuntime::new(ArchiveOptions::default(), budget.clone())?);
        let mut entry = nested(&archive);
        entry.push_str("x.txt")?;
        let resolved = service.resolve_entry(&entry, WorkClass::Background).await?;

        let held = budget.io().ticket(WorkClass::Background).acquire().await?;
        let foreground = tokio::time::timeout(HANG, resolved.materialize_file(WorkClass::Foreground)).await??;
        assert!(foreground.path().exists());
        let background = resolved.materialize_file(WorkClass::Background);
        tokio::pin!(background);
        assert!(futures::poll!(&mut background).is_pending(), "a background extraction waits for the background slot");
        drop(held);
        tokio::time::timeout(HANG, background).await??;
        Ok(())
    }

    #[tokio::test]
    async fn rejects_a_path_nested_deeper_than_the_limit() -> TestResult {
        let dir = tempfile::tempdir()?;
        let service = cached_service(&dir.path().join("cache")).await?;
        let mut path = nested(&dir.path().join("a.7z"));
        for _ in 0..=ArchiveOptions::default().max_nested_depth {
            path.push_str("inner.7z")?;
        }
        let e = service.get_entry(&path, WorkClass::Foreground).await.unwrap_err();
        assert_eq!(*e.kind(), ErrorKind::LimitExceeded);
        Ok(())
    }

    #[tokio::test]
    async fn an_error_names_the_file_that_is_not_an_archive() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("notes.txt");
        tokio::fs::write(&file, b"plain text").await?;
        let service = cached_service(&dir.path().join("cache")).await?;

        let mut path = nested(&file);
        path.push_str("x")?;
        let e = service.get_entry(&path, WorkClass::Foreground).await.unwrap_err();
        assert_eq!(*e.kind(), ErrorKind::UnsupportedType);
        assert!(e.message().unwrap_or_default().contains("notes.txt"), "the message has the segment that did not open");
        Ok(())
    }

    #[tokio::test]
    async fn the_cache_key_follows_the_source_and_the_inner_path() -> TestResult {
        let dir = tempfile::tempdir()?;
        let archive = dir.path().join("a.7z");
        write_7z(&archive, &[("x.png", b"one"), ("y.png", b"two")])?;
        let service = cached_service(&dir.path().join("cache")).await?;

        let local = nested(&archive);
        assert_eq!(service.entry_cache_key(&local).await?, None, "a local path has no key");

        let mut x = nested(&archive);
        x.push_str("x.png")?;
        let mut y = nested(&archive);
        y.push_str("y.png")?;
        let key_x = service.entry_cache_key(&x).await?.ok_or("x")?;
        assert_eq!(service.entry_cache_key(&x).await?, Some(key_x.clone()), "the same entry");
        assert_ne!(service.entry_cache_key(&y).await?, Some(key_x.clone()), "another inner path");

        // The size of the outermost file is part of the key.
        write_7z(&archive, &[("x.png", b"one and more"), ("y.png", b"two")])?;
        assert_ne!(service.entry_cache_key(&x).await?, Some(key_x));
        Ok(())
    }
}
