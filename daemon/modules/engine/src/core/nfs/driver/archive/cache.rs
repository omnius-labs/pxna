use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{core::nfs::MaterializedFile, prelude::*};
use repo::{ExtractedEntry, ExtractionCacheRepo};

use super::identity::{ArchiveIdentity, EntryCacheKey};

mod repo;

const DATABASE_FILE_NAME: &str = "cache.sqlite3";
const FILES_DIR_NAME: &str = "files";
const STAGING_DIR_NAME: &str = "staging";

/// A persistent LRU cache of the Entries extracted from archives, so that a restart of the daemon can reuse them.
///
/// The metadata is in SQLite, and each file is at `files/<first 2 hex digits>/<key>`.
/// An entry is not evicted while a clone of its `MaterializedFile` is alive.
pub struct ExtractionCache {
    root: PathBuf,
    repo: ExtractionCacheRepo,
    capacity_bytes: u64,
    leases: Arc<CacheLeaseTable>,
    // Lookups, publications and evictions run one at a time, so that a file does not disappear before its lease is taken.
    lock: TokioMutex<()>,
    last_accessed: AtomicI64,
}

impl ExtractionCache {
    /// When the initialization fails, recreates `root` and tries once more, and returns `DatabaseError` when that fails too.
    ///
    /// The contents can be extracted again, so losing them is better than a daemon that a damaged cache keeps from starting.
    pub async fn open(root: &Path, capacity_bytes: u64) -> Result<Self> {
        let first = match Self::try_open(root, capacity_bytes).await {
            Ok(cache) => return Ok(cache),
            Err(error) => error,
        };
        warn!(root = ?root, error = ?first, "archive extraction cache is broken, recreating it");

        if let Err(error) = tokio::fs::remove_dir_all(root).await
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(Self::init_error(error));
        }
        Self::try_open(root, capacity_bytes).await.map_err(Self::init_error)
    }

    pub fn staging_dir(&self) -> PathBuf {
        self.root.join(STAGING_DIR_NAME)
    }

    /// Returns the cached file with a lease and updates its last access, or `None` when it is not cached.
    pub async fn lookup(&self, key: &EntryCacheKey, archive: &ArchiveIdentity, inner_path: &str) -> Result<Option<MaterializedFile>> {
        let _lock = self.lock.lock().await;
        self.lookup_locked(key, archive, inner_path).await
    }

    /// Registers a verified staging file, and returns it with a lease.
    ///
    /// When there is no room or the registration fails, the file is returned as a temporary one of its own lease,
    /// so that the caller can still read it.
    pub async fn publish(&self, key: &EntryCacheKey, archive: &ArchiveIdentity, inner_path: &str, staged: PathBuf, size: u64) -> MaterializedFile {
        if size > self.capacity_bytes {
            return MaterializedFile::owned_temp(staged);
        }

        let _lock = self.lock.lock().await;
        match self.lookup_locked(key, archive, inner_path).await {
            Ok(Some(existing)) => {
                Self::remove_file_quietly(&staged).await;
                return existing;
            }
            Ok(None) => {}
            Err(error) => {
                warn!(error = ?error, "failed to look up archive extraction cache before publish");
                return MaterializedFile::owned_temp(staged);
            }
        }

        match self.make_room(size).await {
            Ok(true) => {}
            Ok(false) => return MaterializedFile::owned_temp(staged),
            Err(error) => {
                warn!(error = ?error, "failed to evict archive extraction cache entries");
                return MaterializedFile::owned_temp(staged);
            }
        }

        let path = self.file_path(key);
        let renamed = match path.parent() {
            Some(parent) => match tokio::fs::create_dir_all(parent).await {
                Ok(()) => tokio::fs::rename(&staged, &path).await,
                Err(error) => Err(error),
            },
            None => Err(io::Error::other("cache file path has no parent")),
        };
        if let Err(error) = renamed {
            warn!(error = ?error, "failed to move staged file into archive extraction cache");
            return MaterializedFile::owned_temp(staged);
        }

        if let Err(error) = self.register(key, archive, inner_path, size).await {
            // The next open would remove a file without a row too, but as a temporary file it goes as soon as its lease ends.
            warn!(error = ?error, "failed to register archive extraction cache entry");
            return MaterializedFile::owned_temp(path);
        }

        self.lease(key, path)
    }
}

impl ExtractionCache {
    async fn try_open(root: &Path, capacity_bytes: u64) -> Result<Self> {
        tokio::fs::create_dir_all(root.join(FILES_DIR_NAME)).await?;

        let repo = ExtractionCacheRepo::open(&root.join(DATABASE_FILE_NAME)).await?;
        let latest = repo.latest_access().await?;

        let cache = Self {
            root: root.to_path_buf(),
            repo,
            capacity_bytes,
            leases: Arc::new(CacheLeaseTable::default()),
            lock: TokioMutex::new(()),
            last_accessed: AtomicI64::new(latest),
        };
        cache.reconcile().await?;
        Ok(cache)
    }

    /// A rename and an update of SQLite are not atomic together, so an interrupted run can leave one without the other. Removes what is left.
    async fn reconcile(&self) -> Result<()> {
        let staging = self.staging_dir();
        if let Err(error) = tokio::fs::remove_dir_all(&staging).await
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error.into());
        }
        tokio::fs::create_dir_all(&staging).await?;

        let mut known = HashSet::new();
        for hex in self.repo.keys().await? {
            let file_exists = match EntryCacheKey::from_hex(&hex) {
                Some(key) => tokio::fs::try_exists(self.file_path(&key)).await?,
                None => false,
            };
            if file_exists {
                known.insert(hex);
            } else {
                self.repo.delete(&hex).await?;
            }
        }

        let files_dir = self.root.join(FILES_DIR_NAME);
        let mut shards = tokio::fs::read_dir(&files_dir).await?;
        while let Some(shard) = shards.next_entry().await? {
            if !shard.file_type().await?.is_dir() {
                tokio::fs::remove_file(shard.path()).await?;
                continue;
            }
            let shard_name = shard.file_name().to_string_lossy().into_owned();
            let mut files = tokio::fs::read_dir(shard.path()).await?;
            while let Some(file) = files.next_entry().await? {
                let name = file.file_name().to_string_lossy().into_owned();
                let registered = known.contains(&name) && name.starts_with(&shard_name) && file.file_type().await?.is_file();
                if !registered {
                    Self::remove_path(&file.path()).await?;
                }
            }
        }

        Ok(())
    }

    async fn lookup_locked(&self, key: &EntryCacheKey, archive: &ArchiveIdentity, inner_path: &str) -> Result<Option<MaterializedFile>> {
        let hex = key.to_hex();
        let Some((stored_archive, stored_inner_path)) = self.repo.origin(&hex).await? else {
            return Ok(None);
        };
        if stored_archive != archive.to_hex() || stored_inner_path != inner_path {
            return Ok(None);
        }

        let path = self.file_path(key);
        if !tokio::fs::try_exists(&path).await? {
            self.repo.delete(&hex).await?;
            return Ok(None);
        }

        self.repo.set_last_accessed(&hex, self.next_access()).await?;

        Ok(Some(self.lease(key, path)))
    }

    /// Deletes the entries without a lease, the one used longest ago first, until `incoming` more bytes fit.
    ///
    /// Returns `false` when they do not fit even though only leased entries are left.
    async fn make_room(&self, incoming: u64) -> Result<bool> {
        let mut used = self.repo.total_size().await?;
        if used + incoming <= self.capacity_bytes {
            return Ok(true);
        }

        for (hex, size) in self.repo.sizes_by_last_access().await? {
            let Some(key) = EntryCacheKey::from_hex(&hex) else {
                continue;
            };
            if self.leases.is_leased(&key) {
                continue;
            }

            // The file goes first: a row that is left alone counts as a miss, and is removed later.
            Self::remove_path(&self.file_path(&key)).await?;
            self.repo.delete(&hex).await?;
            used = used.saturating_sub(size);
            if used + incoming <= self.capacity_bytes {
                return Ok(true);
            }
        }

        Ok(false)
    }

    async fn register(&self, key: &EntryCacheKey, archive: &ArchiveIdentity, inner_path: &str, size: u64) -> Result<()> {
        self.repo
            .put(ExtractedEntry {
                key: &key.to_hex(),
                archive_identity: &archive.to_hex(),
                inner_path,
                size,
                last_accessed: self.next_access(),
            })
            .await
    }

    fn lease(&self, key: &EntryCacheKey, path: PathBuf) -> MaterializedFile {
        MaterializedFile::guarded(path, CacheLease::acquire(self.leases.clone(), *key))
    }

    fn file_path(&self, key: &EntryCacheKey) -> PathBuf {
        let hex = key.to_hex();
        self.root.join(FILES_DIR_NAME).join(&hex[..2]).join(hex)
    }

    /// Always increases, so that the LRU order holds even when the wall clock goes back.
    fn next_access(&self) -> i64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_nanos() as i64).unwrap_or(0);
        let mut current = self.last_accessed.load(Ordering::SeqCst);
        loop {
            let next = now.max(current + 1);
            match self.last_accessed.compare_exchange(current, next, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return next,
                Err(actual) => current = actual,
            }
        }
    }

    async fn remove_path(path: &Path) -> Result<()> {
        let result = match tokio::fs::symlink_metadata(path).await {
            Ok(metadata) if metadata.is_dir() => tokio::fs::remove_dir_all(path).await,
            Ok(_) => tokio::fs::remove_file(path).await,
            Err(error) => Err(error),
        };
        match result {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    async fn remove_file_quietly(path: &Path) {
        if let Err(error) = Self::remove_path(path).await {
            warn!(path = ?path, error = ?error, "failed to remove staged file");
        }
    }

    fn init_error<E>(error: E) -> Error
    where
        E: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        Error::from_error(error, ErrorKind::DatabaseError).with_internal_message("failed to initialize archive extraction cache")
    }
}

/// Counts the live leases of each cache entry.
#[derive(Default)]
struct CacheLeaseTable {
    counts: Mutex<HashMap<EntryCacheKey, usize>>,
}

impl CacheLeaseTable {
    fn is_leased(&self, key: &EntryCacheKey) -> bool {
        self.counts.lock().contains_key(key)
    }
}

/// Held by a `MaterializedFile`, and gives the lease back when it is dropped.
struct CacheLease {
    table: Arc<CacheLeaseTable>,
    key: EntryCacheKey,
}

impl CacheLease {
    fn acquire(table: Arc<CacheLeaseTable>, key: EntryCacheKey) -> Self {
        *table.counts.lock().entry(key).or_insert(0) += 1;
        Self { table, key }
    }
}

impl Drop for CacheLease {
    fn drop(&mut self) {
        let mut counts = self.table.counts.lock();
        if let Some(count) = counts.get_mut(&self.key) {
            *count -= 1;
            if *count == 0 {
                counts.remove(&self.key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use testresult::TestResult;

    use crate::core::nfs::driver::archive::SourceFingerprint;

    use super::*;

    fn archive() -> ArchiveIdentity {
        ArchiveIdentity::from_local("/library/a.zip", &SourceFingerprint { size: 1, mtime_s: 0, mtime_ns: 0 })
    }

    async fn stage(cache: &ExtractionCache, content: &[u8]) -> TestResult<PathBuf> {
        let file = tempfile::NamedTempFile::new_in(cache.staging_dir())?;
        let path = file.into_temp_path().keep()?;
        tokio::fs::write(&path, content).await?;
        Ok(path)
    }

    async fn publish(cache: &ExtractionCache, inner_path: &str, content: &[u8]) -> TestResult<MaterializedFile> {
        let staged = stage(cache, content).await?;
        let key = EntryCacheKey::new(&archive(), inner_path);
        Ok(cache.publish(&key, &archive(), inner_path, staged, content.len() as u64).await)
    }

    async fn row_count(cache: &ExtractionCache) -> TestResult<usize> {
        Ok(cache.repo.keys().await?.len())
    }

    #[tokio::test]
    async fn a_published_entry_is_found_only_under_its_own_fields() -> TestResult {
        let dir = tempfile::tempdir()?;
        let cache = ExtractionCache::open(dir.path(), 1024).await?;

        let published = publish(&cache, "a.txt", b"alpha").await?;
        assert!(published.path().starts_with(dir.path().join(FILES_DIR_NAME)));
        drop(published);

        let key = EntryCacheKey::new(&archive(), "a.txt");
        let hit = cache.lookup(&key, &archive(), "a.txt").await?.expect("cache hit");
        assert_eq!(tokio::fs::read(hit.path()).await?, b"alpha");
        assert!(cache.lookup(&key, &archive(), "b.txt").await?.is_none(), "another inner path under the same key is a miss");
        Ok(())
    }

    /// Concurrency: a file that a reader holds must not be evicted under it.
    #[tokio::test]
    async fn an_entry_in_use_is_not_evicted() -> TestResult {
        let dir = tempfile::tempdir()?;
        let cache = ExtractionCache::open(dir.path(), 10).await?;

        let leased = publish(&cache, "leased", b"aaaa").await?;
        let old = publish(&cache, "old", b"bbbb").await?;
        let old_path = old.path().to_path_buf();
        drop(old);

        // `leased` is the oldest but in use, so `old`, the next oldest, is evicted.
        let newer = publish(&cache, "newer", b"cccc").await?;
        assert!(leased.path().exists(), "an entry in use stays");
        assert!(!old_path.exists(), "the oldest entry that nobody holds goes first");
        assert!(newer.path().starts_with(dir.path().join(FILES_DIR_NAME)));
        assert_eq!(row_count(&cache).await?, 2);
        Ok(())
    }

    /// Concurrency: files that readers hold must stay when there is no room. The rows are counted because a caller cannot see what is registered.
    #[tokio::test]
    async fn a_publication_returns_a_temp_when_every_entry_is_in_use() -> TestResult {
        let dir = tempfile::tempdir()?;
        let cache = ExtractionCache::open(dir.path(), 8).await?;

        let first = publish(&cache, "first", b"aaaa").await?;
        let second = publish(&cache, "second", b"bbbb").await?;
        let third = publish(&cache, "third", b"cccc").await?;
        assert!(first.path().exists() && second.path().exists());
        assert!(third.path().starts_with(cache.staging_dir()), "a temp of its own lease");
        assert_eq!(tokio::fs::read(third.path()).await?, b"cccc");

        let third_path = third.path().to_path_buf();
        drop(third);
        assert!(!third_path.exists());
        assert_eq!(row_count(&cache).await?, 2);
        Ok(())
    }

    #[tokio::test]
    async fn an_entry_larger_than_the_capacity_is_not_registered_and_evicts_nothing() -> TestResult {
        let dir = tempfile::tempdir()?;
        let cache = ExtractionCache::open(dir.path(), 4).await?;
        drop(publish(&cache, "small", b"ab").await?);

        let materialized = publish(&cache, "large", b"too large").await?;
        assert_eq!(tokio::fs::read(materialized.path()).await?, b"too large");
        let large = EntryCacheKey::new(&archive(), "large");
        assert!(cache.lookup(&large, &archive(), "large").await?.is_none());
        let small = EntryCacheKey::new(&archive(), "small");
        assert!(cache.lookup(&small, &archive(), "small").await?.is_some(), "the entry that was there stays");
        Ok(())
    }

    /// Compatibility: a database that this version cannot open must not stop the daemon. The file is broken directly because no caller can break it.
    #[tokio::test]
    async fn a_broken_database_is_recreated_once() -> TestResult {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("archive");
        {
            let cache = ExtractionCache::open(&root, 1024).await?;
            drop(publish(&cache, "a.txt", b"alpha").await?);
            cache.repo.db.close().await;
        }
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(root.join(format!("{DATABASE_FILE_NAME}{suffix}")));
        }
        std::fs::write(root.join(DATABASE_FILE_NAME), b"this is not a sqlite database, just some garbage bytes to corrupt it")?;

        let cache = ExtractionCache::open(&root, 1024).await?;
        assert_eq!(row_count(&cache).await?, 0, "the recreated cache is empty");

        // With a file as the parent of the root, the second attempt fails too.
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, b"")?;
        let error = ExtractionCache::open(&blocker.join("archive"), 1024).await.err().expect("open must fail");
        assert_eq!(error.kind(), &ErrorKind::DatabaseError);
        Ok(())
    }

    /// Data that an interrupted run leaves is stored directly, and the next open clears it.
    #[tokio::test]
    async fn opening_the_cache_removes_what_an_interrupted_run_left() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (row_only, file_only, staged) = {
            let cache = ExtractionCache::open(dir.path(), 1024).await?;

            let row_only = publish(&cache, "row-only", b"row").await?.path().to_path_buf();
            std::fs::remove_file(&row_only)?;

            let orphan_key = EntryCacheKey::new(&archive(), "file-only");
            let file_only = cache.file_path(&orphan_key);
            std::fs::create_dir_all(file_only.parent().unwrap())?;
            std::fs::write(&file_only, b"file")?;

            let staged = stage(&cache, b"staged").await?;
            cache.repo.db.close().await;
            (row_only, file_only, staged)
        };

        let cache = ExtractionCache::open(dir.path(), 1024).await?;
        assert_eq!(row_count(&cache).await?, 0, "a row without its file is removed");
        assert!(!row_only.exists());
        assert!(!file_only.exists(), "a file without its row is removed");
        assert!(!staged.exists(), "a staging file that was left is removed");
        assert!(cache.staging_dir().exists());
        Ok(())
    }
}
