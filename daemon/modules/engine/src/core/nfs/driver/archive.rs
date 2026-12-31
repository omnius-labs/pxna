use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use async_trait::async_trait;
use tokio::{io::AsyncReadExt as _, sync::Semaphore};

use crate::{
    core::{
        nfs::{
            MaterializedFile, StagingFile, SymlinkPolicy,
            driver::{FileStorageDriver, FsEntryStream},
        },
        work::{IoPools, IoScope, WorkScheduler},
    },
    model::{FsEntry, FsEntryDetail},
    prelude::*,
};

mod cache;
mod extractor;
pub(crate) mod format;
mod identity;
mod index;
mod index_cache;
mod options;
mod path;
mod sevenz;
mod zip;

use extractor::ArchiveExtractor;
use format::ArchiveFormat;
pub use identity::{ArchiveIdentity, EntryCacheKey, SourceFingerprint};
use index::{ArchiveBlockId, ArchiveIndex};
use index_cache::EstimatedSize;
pub use options::{ArchiveOptions, ArchiveRuntime, ZipLegacyEncoding};

#[derive(Clone)]
enum ArchiveReader {
    Zip(zip::ZipArchive),
    SevenZip(sevenz::SevenZipArchive),
}

/// inspect で得た検証済み index と、entry を取り出すための reader の組。
///
/// 同じ `ArchiveIdentity` の archive を開く driver 間で共有する。
pub(super) struct InspectedArchive {
    reader: ArchiveReader,
    index: ArchiveIndex,
}

impl InspectedArchive {
    async fn inspect(path: PathBuf, name: String, options: ArchiveOptions, io_pools: Arc<IoPools>, io: IoScope<'_>) -> Result<Self> {
        let background = io_pools.background(io).await?;
        let mut file = tokio::fs::File::open(&path).await?;
        let mut head = [0_u8; 6];
        let read = file.read(&mut head).await?;
        let format = ArchiveFormat::detect(&head[..read])?;
        format.validate_extension(Path::new(&name))?;

        match format {
            ArchiveFormat::Zip => {
                let (reader, index) = zip::ZipArchive::inspect(&path, &options).await?;
                Ok(Self {
                    reader: ArchiveReader::Zip(reader),
                    index,
                })
            }
            ArchiveFormat::SevenZip => {
                let (reader, index) = WorkScheduler::run_blocking_with(background, (), move || sevenz::SevenZipArchive::inspect(&path, &options))
                    .await
                    .map_err(|error| error.with_internal_message("join failed"))??;
                Ok(Self {
                    reader: ArchiveReader::SevenZip(reader),
                    index,
                })
            }
        }
    }
}

/// 探査は既存の検証済み索引だけを保持する。新規 inspect や materialize を行わない。
pub struct CachedArchiveFolder {
    inspected: Arc<InspectedArchive>,
    identity: ArchiveIdentity,
    path: String,
}
impl CachedArchiveFolder {
    pub fn identity(&self) -> ArchiveIdentity {
        self.identity
    }
    pub fn has_children(&self, include_hidden: bool, alive: impl Fn() -> bool) -> Option<bool> {
        let mut entries = self.inspected.index.descendants(&self.path, false);
        for _ in 0..128 {
            if !alive() {
                return None;
            }
            let Some(entry) = entries.next() else {
                return Some(false);
            };
            let entry = &entry.fs_entry;
            if !include_hidden && entry.path.rsplit('/').next()?.starts_with('.') {
                continue;
            }
            if entry.is_dir() || matches!(entry.detail, FsEntryDetail::File { archive: true }) {
                return Some(true);
            }
        }
        // EOF の確認も対象上限に含め、128 件で打ち切った場合は unknown とする。
        None
    }
}
impl ArchiveRuntime {
    pub fn cached_folder(&self, mut identity: ArchiveIdentity, segments: &[String]) -> Option<CachedArchiveFolder> {
        let mut rest = segments;
        for _ in 0..self.options().max_nested_depth {
            let inspected = self.index_cache().peek(&identity)?;
            let path = rest.join("/");
            if inspected.index.get(&path).is_some_and(|entry| entry.fs_entry.is_dir()) {
                return Some(CachedArchiveFolder { inspected, identity, path });
            }
            let mut boundary = None;
            for end in 1..=rest.len() {
                let prefix = rest[..end].join("/");
                let entry = inspected.index.get(&prefix)?;
                if matches!(entry.fs_entry.detail, FsEntryDetail::File { archive: true }) {
                    boundary = Some((prefix, end));
                    break;
                }
            }
            let (prefix, end) = boundary?;
            identity = ArchiveIdentity::from_parent(&identity, &prefix);
            rest = &rest[end..];
        }
        None
    }
}

impl EstimatedSize for InspectedArchive {
    fn estimated_size(&self) -> u64 {
        // reader も entry 名を保持するため、index の 2 倍で見積もる。
        const FIXED_BYTES: u64 = 1024;
        let entry_bytes = self.index.estimated_size();
        FIXED_BYTES + entry_bytes * 2
    }
}

/// 1 回の展開で取り出せる file の組。ZIP では 1 つの file、solid 7z では同じ block の file である。
#[derive(Debug, Clone)]
pub struct ArchiveBlockGroup {
    block_id: Option<ArchiveBlockId>,
    paths: Vec<String>,
}

impl ArchiveBlockGroup {
    pub fn paths(&self) -> &[String] {
        &self.paths
    }

    /// archive の中の block の順。block を持たない空の file を先にする。
    fn order(&self) -> usize {
        match self.block_id {
            None => 0,
            Some(ArchiveBlockId::Zip(index) | ArchiveBlockId::SevenZip(index)) => index + 1,
        }
    }
}

pub struct FileStorageArchive {
    source: MaterializedFile,
    identity: ArchiveIdentity,
    source_check: Option<SourceFingerprint>,
    runtime: Arc<ArchiveRuntime>,
    inspected: Arc<InspectedArchive>,
}

impl FileStorageArchive {
    /// `identity` が同じ archive の inspect 結果は `runtime` の index cache から再利用する。
    ///
    /// `name` は拡張子と signature の照合に使う論理 path である。
    /// 内側の archive の実体は extraction cache 上の拡張子のない file なので、`source` の path では照合できない。
    pub async fn open(source: MaterializedFile, name: &str, identity: ArchiveIdentity, runtime: Arc<ArchiveRuntime>, io: IoScope<'_>) -> Result<Self> {
        let path = source.path().to_path_buf();
        let name = name.to_string();
        let options = runtime.options().clone();
        let io_pools = runtime.io_pools().clone();
        // The inspection is shared by its waiters and outlives this call, so it does not borrow the scope of the caller.
        let io = IoScope::detached(io.class());
        let inspected = runtime
            .index_cache()
            .get_or_inspect(identity, move || InspectedArchive::inspect(path, name, options, io_pools, io))
            .await?;

        Ok(Self {
            source,
            identity,
            source_check: None,
            runtime,
            inspected,
        })
    }

    /// extract の前と cache への登録の前に、source が `fingerprint` から変わっていないことを確かめる。
    ///
    /// 最外の local file だけに使う。内側の archive の identity は親から導かれるため、照合は要らない。
    pub fn verify_source(mut self, fingerprint: SourceFingerprint) -> Self {
        self.source_check = Some(fingerprint);
        self
    }

    pub fn identity(&self) -> ArchiveIdentity {
        self.identity
    }

    /// 中のすべての file の entry。ディレクトリと symlink は含めない。
    pub fn files(&self) -> Vec<FsEntry> {
        self.inspected
            .index
            .descendants("", true)
            .filter(|entry| entry.fs_entry.is_file())
            .map(|entry| entry.fs_entry.clone())
            .collect()
    }

    /// `paths` の file を、1 回の展開で取り出せる組にまとめる。組は archive の中の block の順に並ぶ。
    pub fn block_groups(&self, paths: impl IntoIterator<Item = String>) -> Vec<ArchiveBlockGroup> {
        let mut groups: Vec<ArchiveBlockGroup> = Vec::new();
        let mut positions: HashMap<Option<ArchiveBlockId>, usize> = HashMap::new();
        for path in paths {
            let Some(entry) = self.inspected.index.get(&path) else {
                continue;
            };
            if !entry.fs_entry.is_file() {
                continue;
            }
            let position = *positions.entry(entry.block_id).or_insert_with(|| {
                groups.push(ArchiveBlockGroup {
                    block_id: entry.block_id,
                    paths: Vec::new(),
                });
                groups.len() - 1
            });
            groups[position].paths.push(path);
        }
        groups.sort_by_key(ArchiveBlockGroup::order);
        groups
    }

    /// 組の block を 1 回だけ展開し、組の file を一時 file として返す。
    ///
    /// extraction cache を引かず登録もせず、`permits` の上限で decoder を動かす。1 つの file の上限を超える file は返さない。
    pub async fn extract_group(&self, group: &ArchiveBlockGroup, permits: Arc<Semaphore>, io: IoScope<'_>) -> Result<HashMap<String, MaterializedFile>> {
        ArchiveExtractor::extract_uncached(
            self.source.path().to_path_buf(),
            self.source_check,
            self.runtime.clone(),
            self.inspected.clone(),
            group.block_id,
            &group.paths,
            permits,
            io,
        )
        .await
    }

    /// 中の `path` の archive を、取り出した `source` から開く。identity は自身の identity と `path` から導く。
    pub async fn open_inner(&self, path: &str, source: MaterializedFile, io: IoScope<'_>) -> Result<Self> {
        Self::open(source, path, ArchiveIdentity::from_parent(&self.identity, path), self.runtime.clone(), io).await
    }

    fn not_found(path: &str) -> Error {
        Error::new(ErrorKind::NotFound).with_internal_message(format!("archive entry not found: {path}"))
    }

    fn read_only() -> Error {
        Error::new(ErrorKind::ReadOnly).with_internal_message("archive storage is read-only")
    }
}

#[async_trait]
impl FileStorageDriver for FileStorageArchive {
    async fn get_entry(&self, path: &str, _symlink: SymlinkPolicy, _io: IoScope<'_>) -> Result<FsEntry> {
        self.inspected.index.get(path).map(|entry| entry.fs_entry.clone()).ok_or_else(|| Self::not_found(path))
    }

    async fn find_entries<'a>(&self, path: &str, recursive: bool, _io: IoScope<'a>) -> Result<FsEntryStream<'a>> {
        let entry = self.inspected.index.get(path).ok_or_else(|| Self::not_found(path))?;
        if !entry.fs_entry.is_dir() {
            return Err(Error::new(ErrorKind::UnsupportedType).with_internal_message(format!("not a directory: {path}")));
        }
        let entries = self.inspected.index.descendants(path, recursive).map(|entry| entry.fs_entry.clone()).collect::<Vec<_>>();
        Ok(Box::pin(futures::stream::iter(entries.into_iter().map(Ok))))
    }

    async fn exists_file(&self, path: &str, _io: IoScope<'_>) -> Result<bool> {
        Ok(self.inspected.index.get(path).is_some_and(|entry| entry.fs_entry.is_file()))
    }

    async fn exists_dir(&self, path: &str, _io: IoScope<'_>) -> Result<bool> {
        Ok(self.inspected.index.get(path).is_some_and(|entry| entry.fs_entry.is_dir()))
    }

    async fn materialize_file(&self, path: &str, io: IoScope<'_>) -> Result<MaterializedFile> {
        let entry = self.inspected.index.get(path).ok_or_else(|| Self::not_found(path))?;
        if entry.fs_entry.is_symlink() {
            return Err(Error::new(ErrorKind::UnsupportedType).with_internal_message(format!("archive symlink cannot be materialized: {path}")));
        }
        if !entry.fs_entry.is_file() {
            return Err(Error::new(ErrorKind::UnsupportedType).with_internal_message(format!("not a file: {path}")));
        }
        ArchiveExtractor::materialize(
            self.identity,
            self.source.path().to_path_buf(),
            self.source_check,
            self.runtime.clone(),
            self.inspected.clone(),
            entry.clone(),
            io,
        )
        .await
    }

    async fn create_staging(&self, _dst: &str) -> Result<StagingFile> {
        Err(Self::read_only())
    }

    async fn make_dir(&self, _path: &str) -> Result<()> {
        Err(Self::read_only())
    }

    async fn remove_file(&self, _path: &str) -> Result<()> {
        Err(Self::read_only())
    }

    async fn remove_dir(&self, _path: &str) -> Result<()> {
        Err(Self::read_only())
    }

    async fn rename(&self, _src: &str, _dst: &str, _conflict: crate::core::nfs::ConflictPolicy) -> Result<crate::core::nfs::Publish> {
        Err(Self::read_only())
    }
}

pub(super) struct ArchiveError;

impl ArchiveError {
    pub(super) fn invalid_format(message: impl Into<String>) -> Error {
        Error::new(ErrorKind::InvalidFormat).with_internal_message(message.into())
    }

    pub(super) fn invalid_format_from<E>(error: E) -> Error
    where
        E: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        Error::from_error(error, ErrorKind::InvalidFormat)
    }

    pub(super) fn limit_exceeded(message: impl Into<String>) -> Error {
        Error::new(ErrorKind::LimitExceeded).with_internal_message(message.into())
    }

    pub(super) fn limit_exceeded_from<E>(error: E) -> Error
    where
        E: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        Error::from_error(error, ErrorKind::LimitExceeded)
    }

    pub(super) fn source_path(path: PathBuf, error: std::io::Error) -> Error {
        Error::from_error(error, ErrorKind::IoError).with_internal_message(path.display().to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::{io::Cursor, sync::Arc};

    use async_zip::{Compression, StringEncoding, ZipEntryBuilder, ZipString, base::write::ZipFileWriter};
    use futures::TryStreamExt as _;
    use sevenz_rust2::{
        ArchiveEntry as SevenZipEntry, ArchiveWriter, Password, SourceReader,
        encoder_options::{AesEncoderOptions, Lzma2Options},
    };
    use testresult::TestResult;
    use tokio::io::AsyncWriteExt as _;
    use tokio_util::compat::TokioAsyncWriteCompatExt as _;

    use crate::core::work::WorkClass;

    use super::*;

    /// Turns a wait that would never end into a failure of the test.
    const HANG: std::time::Duration = std::time::Duration::from_secs(30);

    struct ZipFixtureEntry {
        name: ZipString,
        mode: Option<u16>,
        content: Vec<u8>,
    }

    async fn write_zip(path: &std::path::Path, entries: Vec<ZipFixtureEntry>) -> TestResult {
        let file = tokio::fs::File::create(path).await?;
        let mut writer = ZipFileWriter::new(file.compat_write());
        for entry in entries {
            let mut builder = ZipEntryBuilder::new(entry.name, Compression::Stored);
            if let Some(mode) = entry.mode {
                builder = builder.unix_permissions(mode);
            }
            writer.write_entry_whole(builder, &entry.content).await?;
        }
        // Dropping a tokio file does not wait for its writes.
        let mut file = writer.close().await?.into_inner();
        file.flush().await?;
        Ok(())
    }

    fn zip_file(name: impl Into<ZipString>, content: impl Into<Vec<u8>>) -> ZipFixtureEntry {
        ZipFixtureEntry {
            name: name.into(),
            mode: Some(0o100644),
            content: content.into(),
        }
    }

    const ENTRIES: &[(&str, &[u8])] = &[("a.txt", b"alpha"), ("b.txt", b"bravo")];

    fn write_7z(path: &std::path::Path, entries: &[(&str, &[u8])], solid: bool) -> TestResult {
        let mut writer = ArchiveWriter::create(path)?;
        if solid {
            writer.push_archive_entries(
                entries.iter().map(|(name, _)| SevenZipEntry::new_file(name)).collect(),
                entries.iter().map(|(_, content)| SourceReader::new(Cursor::new(content.to_vec()))).collect(),
            )?;
        } else {
            for (name, content) in entries {
                writer.push_archive_entry(SevenZipEntry::new_file(name), Some(Cursor::new(content.to_vec())))?;
            }
        }
        writer.finish()?;
        Ok(())
    }

    async fn identity(path: &std::path::Path) -> Result<ArchiveIdentity> {
        let fingerprint = SourceFingerprint::read(path).await?;
        Ok(ArchiveIdentity::from_local(&path.to_string_lossy(), &fingerprint))
    }

    async fn open(path: &std::path::Path, options: ArchiveOptions) -> Result<FileStorageArchive> {
        let identity = identity(path).await?;
        FileStorageArchive::open(
            MaterializedFile::borrowed(path),
            &path.to_string_lossy(),
            identity,
            Arc::new(ArchiveRuntime::new(options, Arc::new(IoPools::default()))?),
            IoScope::detached(WorkClass::Foreground),
        )
        .await
    }

    async fn cached_runtime(dir: &std::path::Path, options: ArchiveOptions) -> Result<Arc<ArchiveRuntime>> {
        Ok(Arc::new(ArchiveRuntime::open(options, dir, Arc::new(IoPools::default())).await?))
    }

    async fn open_with(path: &std::path::Path, runtime: &Arc<ArchiveRuntime>) -> Result<FileStorageArchive> {
        FileStorageArchive::open(
            MaterializedFile::borrowed(path),
            &path.to_string_lossy(),
            identity(path).await?,
            runtime.clone(),
            IoScope::detached(WorkClass::Foreground),
        )
        .await
    }

    fn count_files(dir: &std::path::Path) -> std::io::Result<usize> {
        let mut count = 0;
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                count += count_files(&entry.path())?;
            } else {
                count += 1;
            }
        }
        Ok(count)
    }

    fn patch_first_central_directory(path: &std::path::Path, field_offset: usize, patch: impl FnOnce(&mut [u8])) -> TestResult {
        let mut bytes = std::fs::read(path)?;
        let offset = bytes
            .windows(4)
            .position(|window| window == b"PK\x01\x02")
            .ok_or_else(|| std::io::Error::other("central directory not found"))?;
        patch(&mut bytes[offset + field_offset..]);
        std::fs::write(path, bytes)?;
        Ok(())
    }

    #[tokio::test]
    async fn lists_and_extracts_the_entries_of_a_zip_and_rejects_changes() -> TestResult {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("sample.zip");
        write_zip(&path, vec![zip_file("a/b.txt", b"hello".to_vec()), zip_file("root.txt", b"root".to_vec())]).await?;
        let driver = open(&path, ArchiveOptions::default()).await?;

        assert!(driver.exists_dir("", IoScope::detached(WorkClass::Foreground)).await?);
        assert!(driver.exists_dir("a", IoScope::detached(WorkClass::Foreground)).await?);
        assert!(driver.exists_file("a/b.txt", IoScope::detached(WorkClass::Foreground)).await?);
        let root = driver
            .find_entries("", false, IoScope::detached(WorkClass::Foreground))
            .await?
            .try_collect::<Vec<_>>()
            .await?;
        assert_eq!(root.iter().map(|entry| entry.path.as_str()).collect::<Vec<_>>(), ["a", "root.txt"]);
        let recursive = driver
            .find_entries("", true, IoScope::detached(WorkClass::Foreground))
            .await?
            .try_collect::<Vec<_>>()
            .await?;
        assert_eq!(recursive.iter().map(|entry| entry.path.as_str()).collect::<Vec<_>>(), ["a", "a/b.txt", "root.txt"]);

        let materialized = driver.materialize_file("a/b.txt", IoScope::detached(WorkClass::Foreground)).await?;
        let target_path = materialized.path().to_path_buf();
        assert_eq!(tokio::fs::read(&target_path).await?, b"hello");
        assert!(target_path.exists());
        drop(materialized);
        assert!(!target_path.exists());

        assert_eq!(
            driver
                .get_entry("missing", SymlinkPolicy::NoFollow, IoScope::detached(WorkClass::Foreground))
                .await
                .unwrap_err()
                .kind(),
            &ErrorKind::NotFound
        );
        assert_eq!(driver.create_staging("").await.err().unwrap().kind(), &ErrorKind::ReadOnly);
        assert_eq!(driver.make_dir("x").await.unwrap_err().kind(), &ErrorKind::ReadOnly);
        assert_eq!(driver.remove_file("x").await.unwrap_err().kind(), &ErrorKind::ReadOnly);
        assert_eq!(driver.remove_dir("x").await.unwrap_err().kind(), &ErrorKind::ReadOnly);
        assert_eq!(
            driver.rename("x", "y", crate::core::nfs::ConflictPolicy::Fail).await.unwrap_err().kind(),
            &ErrorKind::ReadOnly
        );
        Ok(())
    }

    #[tokio::test]
    async fn decodes_a_legacy_zip_name_only_when_the_encoding_is_set() -> TestResult {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("legacy.zip");
        let (name, _, _) = encoding_rs::SHIFT_JIS.encode("画像/猫.txt");
        write_zip(&path, vec![zip_file(ZipString::new(name.into_owned(), StringEncoding::Raw), b"cat".to_vec())]).await?;

        let driver = open(&path, ArchiveOptions::default()).await?;
        assert!(driver.exists_file("画像/猫.txt", IoScope::detached(WorkClass::Foreground)).await?);

        let error = open(
            &path,
            ArchiveOptions {
                zip_legacy_encoding: ZipLegacyEncoding::None,
                ..ArchiveOptions::default()
            },
        )
        .await
        .err()
        .unwrap();
        assert_eq!(error.kind(), &ErrorKind::InvalidFormat);
        Ok(())
    }

    #[tokio::test]
    async fn a_zip_symlink_has_no_target_and_is_not_extracted() -> TestResult {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("symlink.zip");
        write_zip(
            &path,
            vec![ZipFixtureEntry {
                name: "link".into(),
                mode: Some(0o120777),
                content: b"target.txt".to_vec(),
            }],
        )
        .await?;
        let driver = open(&path, ArchiveOptions::default()).await?;
        assert_eq!(
            driver.get_entry("link", SymlinkPolicy::Follow, IoScope::detached(WorkClass::Foreground)).await?.detail,
            FsEntryDetail::Link { target: None, target_kind: None }
        );
        assert_eq!(
            driver.materialize_file("link", IoScope::detached(WorkClass::Foreground)).await.unwrap_err().kind(),
            &ErrorKind::UnsupportedType
        );
        Ok(())
    }

    #[tokio::test]
    async fn reports_the_kind_of_each_broken_archive() -> TestResult {
        let temp = tempfile::tempdir()?;

        let encrypted = temp.path().join("encrypted.zip");
        write_zip(&encrypted, vec![zip_file("a.txt", b"alpha".to_vec())]).await?;
        patch_first_central_directory(&encrypted, 8, |bytes| {
            let flags = u16::from_le_bytes(bytes[..2].try_into().unwrap()) | 1;
            bytes[..2].copy_from_slice(&flags.to_le_bytes());
        })?;
        let mut encrypted_bytes = std::fs::read(&encrypted)?;
        let local_flags = u16::from_le_bytes(encrypted_bytes[6..8].try_into().unwrap()) | 1;
        encrypted_bytes[6..8].copy_from_slice(&local_flags.to_le_bytes());
        std::fs::write(&encrypted, encrypted_bytes)?;
        assert_eq!(open(&encrypted, ArchiveOptions::default()).await.err().unwrap().kind(), &ErrorKind::PasswordRequired);

        let corrupt = temp.path().join("corrupt.zip");
        write_zip(&corrupt, vec![zip_file("a.txt", b"alpha".to_vec())]).await?;
        patch_first_central_directory(&corrupt, 16, |bytes| bytes[..4].copy_from_slice(&0_u32.to_le_bytes()))?;
        let driver = open(&corrupt, ArchiveOptions::default()).await?;
        assert_eq!(
            driver.materialize_file("a.txt", IoScope::detached(WorkClass::Foreground)).await.unwrap_err().kind(),
            &ErrorKind::InvalidFormat
        );

        let mismatch = temp.path().join("mismatch.7z");
        write_zip(&mismatch, vec![zip_file("a.txt", b"alpha".to_vec())]).await?;
        assert_eq!(open(&mismatch, ArchiveOptions::default()).await.err().unwrap().kind(), &ErrorKind::InvalidFormat);

        let unknown = temp.path().join("unknown.bin");
        std::fs::write(&unknown, b"not an archive")?;
        assert_eq!(open(&unknown, ArchiveOptions::default()).await.err().unwrap().kind(), &ErrorKind::UnsupportedType);

        let malformed = temp.path().join("malformed.7z");
        std::fs::write(&malformed, b"7z\xBC\xAF\x27\x1C")?;
        assert_eq!(open(&malformed, ArchiveOptions::default()).await.err().unwrap().kind(), &ErrorKind::InvalidFormat);
        Ok(())
    }

    #[tokio::test]
    async fn enforces_the_limits_of_entries_files_and_blocks() -> TestResult {
        let temp = tempfile::tempdir()?;
        let zip = temp.path().join("limits.zip");
        write_zip(&zip, vec![zip_file("a.txt", b"alpha".to_vec())]).await?;

        let error = open(
            &zip,
            ArchiveOptions {
                max_entry_count: 1,
                ..ArchiveOptions::default()
            },
        )
        .await
        .err()
        .unwrap();
        assert_eq!(error.kind(), &ErrorKind::LimitExceeded);

        let driver = open(
            &zip,
            ArchiveOptions {
                max_materialized_file_size: 4,
                ..ArchiveOptions::default()
            },
        )
        .await?;
        assert_eq!(
            driver.materialize_file("a.txt", IoScope::detached(WorkClass::Foreground)).await.unwrap_err().kind(),
            &ErrorKind::LimitExceeded
        );

        let driver = open(
            &zip,
            ArchiveOptions {
                max_block_extract_bytes: 4,
                ..ArchiveOptions::default()
            },
        )
        .await?;
        assert_eq!(
            driver.materialize_file("a.txt", IoScope::detached(WorkClass::Foreground)).await.unwrap_err().kind(),
            &ErrorKind::LimitExceeded
        );
        Ok(())
    }

    #[tokio::test]
    async fn the_files_of_one_7z_block_form_one_group() -> TestResult {
        let temp = tempfile::tempdir()?;
        for (solid, expected) in [(true, vec![vec!["a.txt", "b.txt"]]), (false, vec![vec!["a.txt"], vec!["b.txt"]])] {
            let path = temp.path().join(format!("solid-{solid}.7z"));
            write_7z(&path, ENTRIES, solid)?;
            let driver = open(&path, ArchiveOptions::default()).await?;
            let groups = driver.block_groups(["a.txt", "b.txt"].map(String::from));
            assert_eq!(groups.iter().map(|group| group.paths().to_vec()).collect::<Vec<_>>(), expected, "solid: {solid}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn handles_7z_encryption_anti_items_and_symlinks() -> TestResult {
        let temp = tempfile::tempdir()?;

        let encrypted = temp.path().join("encrypted.7z");
        let mut writer = ArchiveWriter::create(&encrypted)?;
        writer.set_content_methods(vec![AesEncoderOptions::new(Password::new("secret")).into(), Lzma2Options::default().into()]);
        writer.push_archive_entry(SevenZipEntry::new_file("a.txt"), Some(Cursor::new(b"alpha".to_vec())))?;
        writer.finish()?;
        assert_eq!(open(&encrypted, ArchiveOptions::default()).await.err().unwrap().kind(), &ErrorKind::PasswordRequired);

        let anti = temp.path().join("anti.7z");
        let mut writer = ArchiveWriter::create(&anti)?;
        let mut entry = SevenZipEntry::new_file("deleted.txt");
        entry.is_anti_item = true;
        writer.push_archive_entry::<Cursor<Vec<u8>>>(entry, None)?;
        writer.finish()?;
        assert_eq!(open(&anti, ArchiveOptions::default()).await.err().unwrap().kind(), &ErrorKind::InvalidFormat);

        let symlink = temp.path().join("symlink.7z");
        let mut writer = ArchiveWriter::create(&symlink)?;
        let mut entry = SevenZipEntry::new_file("link");
        entry.has_windows_attributes = true;
        entry.windows_attributes = 0x8000 | (0o120777 << 16);
        writer.push_archive_entry(entry, Some(Cursor::new(b"target.txt".to_vec())))?;
        writer.finish()?;
        let driver = open(&symlink, ArchiveOptions::default()).await?;
        assert_eq!(
            driver.get_entry("link", SymlinkPolicy::Follow, IoScope::detached(WorkClass::Foreground)).await?.detail,
            FsEntryDetail::Link { target: None, target_kind: None }
        );
        assert_eq!(
            driver.materialize_file("link", IoScope::detached(WorkClass::Foreground)).await.unwrap_err().kind(),
            &ErrorKind::UnsupportedType
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_driver_keeps_the_lease_of_its_source() -> TestResult {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("leased.zip");
        write_zip(&path, vec![zip_file("a.txt", b"alpha".to_vec())]).await?;
        let source = MaterializedFile::owned_temp(&path);
        let driver = FileStorageArchive::open(
            source.clone(),
            &path.to_string_lossy(),
            identity(&path).await?,
            Arc::new(ArchiveRuntime::new(ArchiveOptions::default(), Arc::new(IoPools::default()))?),
            IoScope::detached(WorkClass::Foreground),
        )
        .await?;
        drop(source);
        assert!(path.exists());
        drop(driver);
        assert!(!path.exists());
        Ok(())
    }

    #[tokio::test]
    async fn extract_group_uses_its_own_permits_and_leaves_no_file_behind() -> TestResult {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("solid.7z");
        write_7z(&path, ENTRIES, true)?;
        let cache_dir = temp.path().join("cache");
        let options = ArchiveOptions {
            max_concurrent_extractions: 1,
            ..ArchiveOptions::default()
        };
        let runtime = cached_runtime(&cache_dir, options).await?;
        let driver = open_with(&path, &runtime).await?;
        let groups = driver.block_groups(["a.txt", "b.txt"].map(String::from));

        // An extraction for a viewer holds the only permit of the runtime.
        let (started, ready) = tokio::sync::oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let viewer_runtime = runtime.clone();
        let viewer = tokio::spawn(async move {
            viewer_runtime
                .run_blocking(IoScope::detached(WorkClass::Foreground), move || {
                    let _ = started.send(());
                    let _ = wait.recv();
                    Ok(())
                })
                .await
        });
        tokio::time::timeout(HANG, ready).await??;
        let extraction = driver.extract_group(&groups[0], Arc::new(Semaphore::new(1)), IoScope::detached(WorkClass::Foreground));
        let files = tokio::time::timeout(HANG, extraction).await??;
        release.send(())?;
        tokio::time::timeout(HANG, viewer).await???;

        assert_eq!(files.len(), 2);
        assert_eq!(std::fs::read(files["b.txt"].path())?, b"bravo");
        assert_eq!(count_files(&cache_dir.join("files"))?, 0, "the extraction cache holds none of them");
        let paths = files.values().map(|file| file.path().to_path_buf()).collect::<Vec<_>>();
        drop(files);
        assert!(paths.iter().all(|path| !path.exists()));
        Ok(())
    }

    #[tokio::test]
    async fn extract_group_reads_the_entries_of_a_zip() -> TestResult {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("sample.zip");
        write_zip(&path, vec![zip_file("a.jpg", b"alpha".to_vec()), zip_file("dir/b.jpg", b"bravo".to_vec())]).await?;
        let driver = open(&path, ArchiveOptions::default()).await?;
        let groups = driver.block_groups(driver.files().into_iter().map(|entry| entry.path));
        assert_eq!(groups.iter().map(|group| group.paths().to_vec()).collect::<Vec<_>>(), [vec!["a.jpg"], vec!["dir/b.jpg"]]);

        let files = driver
            .extract_group(&groups[1], Arc::new(Semaphore::new(1)), IoScope::detached(WorkClass::Foreground))
            .await?;
        assert_eq!(files.len(), 1);
        assert_eq!(std::fs::read(files["dir/b.jpg"].path())?, b"bravo");
        Ok(())
    }

    #[tokio::test]
    async fn one_extraction_caches_every_file_of_the_block() -> TestResult {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("solid.7z");
        write_7z(&path, ENTRIES, true)?;
        let runtime = cached_runtime(&temp.path().join("cache"), ArchiveOptions::default()).await?;
        let driver = open_with(&path, &runtime).await?;
        drop(driver.materialize_file("a.txt", IoScope::detached(WorkClass::Foreground)).await?);

        // Without the source, only the cache can return a file.
        std::fs::remove_file(&path)?;
        for (name, content) in ENTRIES {
            let cached = driver.materialize_file(name, IoScope::detached(WorkClass::Foreground)).await?;
            assert_eq!(std::fs::read(cached.path())?, *content, "{name}");
        }
        Ok(())
    }

    /// Compatibility: a later run of the program reads what an earlier one stored.
    #[tokio::test]
    async fn the_cache_survives_a_restart() -> TestResult {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("sample.7z");
        write_7z(&path, ENTRIES, false)?;
        let cache_dir = temp.path().join("cache");
        {
            let runtime = cached_runtime(&cache_dir, ArchiveOptions::default()).await?;
            let extracted = open_with(&path, &runtime)
                .await?
                .materialize_file("a.txt", IoScope::detached(WorkClass::Foreground))
                .await?;
            // Only the cache can return this content.
            std::fs::write(extracted.path(), b"cache")?;
        }

        let runtime = cached_runtime(&cache_dir, ArchiveOptions::default()).await?;
        let cached = open_with(&path, &runtime)
            .await?
            .materialize_file("a.txt", IoScope::detached(WorkClass::Foreground))
            .await?;
        assert_eq!(std::fs::read(cached.path())?, b"cache");
        Ok(())
    }

    #[tokio::test]
    async fn a_changed_source_is_extracted_again() -> TestResult {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("sample.7z");
        let runtime = cached_runtime(&temp.path().join("cache"), ArchiveOptions::default()).await?;
        let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        let later = time + std::time::Duration::from_secs(1);
        for (change, content, modified) in [("first", "alpha", time), ("modification time", "bravo", later), ("size", "a longer content", later)] {
            write_7z(&path, &[("a.txt", content.as_bytes())], false)?;
            std::fs::File::options().write(true).open(&path)?.set_modified(modified)?;
            let extracted = open_with(&path, &runtime)
                .await?
                .materialize_file("a.txt", IoScope::detached(WorkClass::Foreground))
                .await?;
            assert_eq!(std::fs::read(extracted.path())?, content.as_bytes(), "{change}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_source_that_changed_after_the_open_is_rejected_and_leaves_no_file() -> TestResult {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("sample.7z");
        write_7z(&path, ENTRIES, false)?;
        let cache_dir = temp.path().join("cache");
        let runtime = cached_runtime(&cache_dir, ArchiveOptions::default()).await?;
        let fingerprint = SourceFingerprint::read(&path).await?;
        let driver = open_with(&path, &runtime).await?.verify_source(fingerprint);

        let modified = std::fs::metadata(&path)?.modified()? + std::time::Duration::from_secs(3600);
        std::fs::File::options().write(true).open(&path)?.set_modified(modified)?;

        let error = driver.materialize_file("a.txt", IoScope::detached(WorkClass::Foreground)).await.unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::SourceChanged);
        assert_eq!(count_files(&cache_dir.join("staging"))?, 0, "staging");
        assert_eq!(count_files(&cache_dir.join("files"))?, 0, "files");
        Ok(())
    }
}
