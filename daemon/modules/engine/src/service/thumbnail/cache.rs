use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
    time::Duration,
};

use tokio_util::bytes::Bytes;
use tracing::Instrument as _;

use crate::{perf_span, prelude::*};
use repo::{ImageEntry, ThumbnailCacheRepo};

use super::key::ThumbnailKey;

mod repo;

const DATABASE_FILE_NAME: &str = "cache.sqlite3";
const FILES_DIR_NAME: &str = "files";
const STAGING_DIR_NAME: &str = "staging";
/// How long updates of the recency are collected before they are written to the index.
const TOUCH_FLUSH_DELAY: Duration = Duration::from_millis(500);

/// A share of the capacity. Images for display are ten times larger than thumbnails and sprite sheets, so each kind has its own share and does not evict the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheBucket {
    Thumbnail,
    Display,
}

impl CacheBucket {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Thumbnail => "thumbnail",
            Self::Display => "display",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThumbnailCacheOptions {
    pub thumbnail_capacity_bytes: u64,
    pub display_capacity_bytes: u64,
}

impl ThumbnailCacheOptions {
    fn capacity(&self, bucket: CacheBucket) -> u64 {
        match bucket {
            CacheBucket::Thumbnail => self.thumbnail_capacity_bytes,
            CacheBucket::Display => self.display_capacity_bytes,
        }
    }

    fn validate(&self) -> Result<()> {
        if self.thumbnail_capacity_bytes == 0 || self.display_capacity_bytes == 0 {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message("thumbnail cache capacities must be greater than zero"));
        }
        Ok(())
    }
}

/// An image of the cache. Only a sprite sheet has a `frame_count`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedImage {
    pub bytes: Bytes,
    pub frame_count: Option<u32>,
}

/// A persistent LRU cache of the generated thumbnails, so that a restart can reuse them.
///
/// The index is in SQLite, and each image is at `files/<first 2 hex digits>/<key>`.
/// Each bucket evicts the images used longest ago. There is no TTL.
pub struct ThumbnailCache {
    root: PathBuf,
    repo: ThumbnailCacheRepo,
    options: ThumbnailCacheOptions,
    // Writes and evictions run one at a time, so that the index and the files stay in step.
    lock: Arc<TokioMutex<()>>,
    last_accessed: AtomicI64,
    // A read does not wait for its recency to be written: several are written to the index together.
    pending_touches: Arc<PendingTouches>,
}

#[derive(Default)]
struct PendingTouches {
    entries: StdMutex<HashMap<String, i64>>,
    scheduled: AtomicBool,
}

impl ThumbnailCache {
    /// When the initialization fails, recreates `root` and tries once more, and returns `DatabaseError` when that fails too.
    ///
    /// The contents can be generated again, so losing them is better than a daemon that a damaged cache keeps from starting.
    pub async fn open(root: &Path, options: ThumbnailCacheOptions) -> Result<Self> {
        options.validate()?;

        let first = match Self::try_open(root, options).await {
            Ok(cache) => return Ok(cache),
            Err(error) => error,
        };
        warn!(root = ?root, error = ?first, "thumbnail cache is broken, recreating it");

        if let Err(error) = tokio::fs::remove_dir_all(root).await
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(Self::init_error(error));
        }
        Self::try_open(root, options).await.map_err(Self::init_error)
    }

    pub async fn get(&self, key: &ThumbnailKey) -> Result<Option<CachedImage>> {
        let Some(frame_count) = self.repo.frame_count(key.hex()).instrument(perf_span!("thumbnail_cache_lookup")).await? else {
            return Ok(None);
        };

        let bytes = match tokio::fs::read(self.file_path(key)).instrument(perf_span!("thumbnail_cache_read")).await {
            Ok(bytes) => Bytes::from(bytes),
            // An eviction can remove the file in between, which counts as a miss.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };

        self.touch_later(key);
        Ok(Some(CachedImage { bytes, frame_count }))
    }

    /// Whether the index has the key. It does not read the file or update the recency, so a caller can skip work that is already cached.
    pub async fn contains(&self, key: &ThumbnailKey) -> Result<bool> {
        self.repo.contains(key.hex()).instrument(perf_span!("thumbnail_cache_contains")).await
    }

    /// Stores several entries with one lock, one recency flush, one transaction, and one eviction per bucket.
    ///
    /// `last_accessed` follows the input order, so the last entries are the newest and a small bucket evicts the first ones.
    /// The result has one flag per input entry: `false` for an entry that alone exceeds its bucket, which is skipped.
    /// An I/O or SQL error fails the call; files already staged are removed, and files already published are reconciled on the next open.
    pub async fn put_many(&self, entries: &[(&ThumbnailKey, CacheBucket, &CachedImage)]) -> Result<Vec<bool>> {
        let storable: Vec<bool> = entries
            .iter()
            .map(|(_, bucket, image)| image.bytes.len() as u64 <= self.options.capacity(*bucket))
            .collect();

        // The files are written to staging outside the lock, which covers only their publication and the update of the index.
        let mut staged = Vec::new();
        for ((_, _, image), storable) in entries.iter().zip(&storable) {
            if !storable {
                continue;
            }
            let path = self.root.join(STAGING_DIR_NAME).join(uuid::Uuid::new_v4().to_string());
            staged.push(path.clone());
            if let Err(error) = tokio::fs::write(&path, &image.bytes).await {
                Self::remove_staged(&staged).await;
                return Err(error.into());
            }
        }
        if staged.is_empty() {
            return Ok(storable);
        }

        let published = self.publish_staged(entries, &storable, &staged).await;
        if published.is_err() {
            Self::remove_staged(&staged).await;
        }
        published?;
        Ok(storable)
    }

    async fn remove_staged(staged: &[PathBuf]) {
        for path in staged {
            let _ = tokio::fs::remove_file(path).await;
        }
    }

    async fn publish_staged(&self, entries: &[(&ThumbnailKey, CacheBucket, &CachedImage)], storable: &[bool], staged: &[PathBuf]) -> Result<()> {
        let _guard = self.lock.lock().await;
        // The collected updates go first, so that the eviction sees the latest recency.
        Self::flush_touches(&self.repo, &self.pending_touches).await?;

        let stored = entries.iter().zip(storable).filter(|(_, storable)| **storable).map(|(entry, _)| entry);
        for ((key, _, _), staged) in stored.clone().zip(staged) {
            let published = self.file_path(key);
            if let Some(parent) = published.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            tokio::fs::rename(staged, &published).await?;
        }

        let mut rows = Vec::new();
        let mut buckets = Vec::new();
        for (key, bucket, image) in stored {
            rows.push(ImageEntry {
                key: key.hex(),
                bucket: *bucket,
                size: image.bytes.len() as u64,
                frame_count: image.frame_count,
                last_accessed: self.next_access(),
            });
            if !buckets.contains(bucket) {
                buckets.push(*bucket);
            }
        }
        self.repo.put_many(&rows).await?;

        for bucket in buckets {
            self.evict(bucket).await?;
        }
        Ok(())
    }
}

impl ThumbnailCache {
    async fn try_open(root: &Path, options: ThumbnailCacheOptions) -> Result<Self> {
        tokio::fs::create_dir_all(root.join(FILES_DIR_NAME)).await?;

        let repo = ThumbnailCacheRepo::open(&root.join(DATABASE_FILE_NAME)).await?;
        let latest = repo.latest_access().await?;

        let cache = Self {
            root: root.to_path_buf(),
            repo,
            options,
            lock: Arc::new(TokioMutex::new(())),
            last_accessed: AtomicI64::new(latest),
            pending_touches: Arc::default(),
        };
        cache.reconcile().await?;
        Ok(cache)
    }

    /// A rename and an update of SQLite are not atomic together, so an interrupted run can leave one without the other. Removes what is left.
    async fn reconcile(&self) -> Result<()> {
        let staging = self.root.join(STAGING_DIR_NAME);
        if let Err(error) = tokio::fs::remove_dir_all(&staging).await
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error.into());
        }
        tokio::fs::create_dir_all(&staging).await?;

        let mut known = HashSet::new();
        for hex in self.repo.keys().await? {
            let file_exists = match ThumbnailKey::from_hex(&hex) {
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
            let mut files = tokio::fs::read_dir(shard.path()).await?;
            while let Some(file) = files.next_entry().await? {
                let name = file.file_name().to_string_lossy().into_owned();
                if !known.contains(&name) {
                    tokio::fs::remove_file(file.path()).await?;
                }
            }
        }
        Ok(())
    }

    /// Deletes the images of the bucket used longest ago until the bucket fits its capacity. The caller holds `lock`.
    async fn evict(&self, bucket: CacheBucket) -> Result<()> {
        let capacity = self.options.capacity(bucket);
        // The total is read once, and the size of each deleted entry is subtracted from it.
        let mut total = self.repo.total_size(bucket).await?;
        while total > capacity {
            let Some((hex, size)) = self.repo.oldest(bucket).await? else {
                return Ok(());
            };

            self.repo.delete(&hex).await?;
            total = total.saturating_sub(size);
            if let Some(key) = ThumbnailKey::from_hex(&hex)
                && let Err(error) = tokio::fs::remove_file(self.file_path(&key)).await
                && error.kind() != io::ErrorKind::NotFound
            {
                return Err(error.into());
            }
        }
        Ok(())
    }

    fn file_path(&self, key: &ThumbnailKey) -> PathBuf {
        self.root.join(FILES_DIR_NAME).join(&key.hex()[..2]).join(key.hex())
    }

    /// Collects the update of the recency, and writes the collected ones together after a delay. The caller does not wait for the write.
    fn touch_later(&self, key: &ThumbnailKey) {
        self.pending_touches
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.hex().to_string(), self.next_access());
        if self.pending_touches.scheduled.swap(true, Ordering::SeqCst) {
            return;
        }

        let repo = self.repo.clone();
        let lock = self.lock.clone();
        let pending = self.pending_touches.clone();
        tokio::spawn(async move {
            tokio::time::sleep(TOUCH_FLUSH_DELAY).await;
            let _guard = lock.lock().await;
            pending.scheduled.store(false, Ordering::SeqCst);
            if let Err(error) = Self::flush_touches(&repo, &pending).await {
                warn!(error = ?error, "failed to update thumbnail cache recency");
            }
        });
    }

    /// Writes the collected updates of the recency. The caller holds `lock`.
    async fn flush_touches(repo: &ThumbnailCacheRepo, pending: &PendingTouches) -> Result<()> {
        let touches = std::mem::take(&mut *pending.entries.lock().unwrap_or_else(|e| e.into_inner()));
        if touches.is_empty() {
            return Ok(());
        }

        repo.touch_many(&touches).await
    }

    fn next_access(&self) -> i64 {
        self.last_accessed.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn init_error(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Error {
        Error::from_error(error, ErrorKind::DatabaseError).with_internal_message("failed to initialize the thumbnail cache")
    }
}

#[cfg(test)]
mod tests {
    use testresult::TestResult;

    use super::*;

    const OPTIONS: ThumbnailCacheOptions = ThumbnailCacheOptions {
        thumbnail_capacity_bytes: 10,
        display_capacity_bytes: 100,
    };

    fn key(seed: u8) -> ThumbnailKey {
        ThumbnailKey::from_digest(&[seed; 32])
    }

    fn image(len: usize, frame_count: Option<u32>) -> CachedImage {
        CachedImage {
            bytes: Bytes::from(vec![7_u8; len]),
            frame_count,
        }
    }

    async fn open(dir: &Path) -> Result<ThumbnailCache> {
        ThumbnailCache::open(&dir.join("thumbnail"), OPTIONS).await
    }

    /// Stores one image, and returns whether it was cached.
    async fn put(cache: &ThumbnailCache, seed: u8, bucket: CacheBucket, image: CachedImage) -> Result<bool> {
        Ok(cache.put_many(&[(&key(seed), bucket, &image)]).await?[0])
    }

    #[tokio::test]
    async fn stores_and_reads_images() -> TestResult {
        let dir = tempfile::tempdir()?;
        let cache = open(dir.path()).await?;
        assert_eq!(cache.get(&key(1)).await?, None);

        assert!(put(&cache, 1, CacheBucket::Thumbnail, image(4, Some(8))).await?);
        assert!(put(&cache, 2, CacheBucket::Thumbnail, image(3, None)).await?);
        assert_eq!(cache.get(&key(1)).await?, Some(image(4, Some(8))));
        assert_eq!(cache.get(&key(2)).await?, Some(image(3, None)));

        drop(cache);
        let reopened = open(dir.path()).await?;
        assert_eq!(reopened.get(&key(1)).await?, Some(image(4, Some(8))), "the image survives a reopen");
        Ok(())
    }

    #[tokio::test]
    async fn contains_answers_from_the_index_only() -> TestResult {
        let dir = tempfile::tempdir()?;
        let cache = open(dir.path()).await?;
        assert!(!cache.contains(&key(1)).await?);

        assert!(put(&cache, 1, CacheBucket::Thumbnail, image(4, None)).await?);
        assert!(cache.contains(&key(1)).await?);

        tokio::fs::remove_file(cache.file_path(&key(1))).await?;
        assert!(cache.contains(&key(1)).await?, "the index still has the key, and the file is not read");
        assert_eq!(cache.get(&key(1)).await?, None, "a read finds the missing file");
        Ok(())
    }

    #[tokio::test]
    async fn put_many_stores_several_and_skips_the_oversized() -> TestResult {
        let dir = tempfile::tempdir()?;
        let cache = open(dir.path()).await?;
        let (a, b, c) = (image(3, None), image(11, None), image(4, Some(8)));
        let stored = cache
            .put_many(&[
                (&key(1), CacheBucket::Thumbnail, &a),
                (&key(2), CacheBucket::Thumbnail, &b),
                (&key(3), CacheBucket::Display, &c),
            ])
            .await?;
        assert_eq!(stored, [true, false, true], "an entry larger than its bucket is skipped");
        assert_eq!(cache.get(&key(1)).await?, Some(a));
        assert_eq!(cache.get(&key(2)).await?, None);
        assert_eq!(cache.get(&key(3)).await?, Some(c));
        assert_eq!(cache.put_many(&[]).await?, Vec::<bool>::new());
        Ok(())
    }

    #[tokio::test]
    async fn put_many_evicts_the_first_entries_and_keeps_the_last() -> TestResult {
        let dir = tempfile::tempdir()?;
        let cache = open(dir.path()).await?;
        // The thumbnail bucket holds 10 bytes: the three companions (4 each) cannot stay with the primary (6).
        let (c1, c2, c3, primary) = (image(4, None), image(4, None), image(4, None), image(6, None));
        cache
            .put_many(&[
                (&key(1), CacheBucket::Thumbnail, &c1),
                (&key(2), CacheBucket::Thumbnail, &c2),
                (&key(3), CacheBucket::Thumbnail, &c3),
                (&key(4), CacheBucket::Thumbnail, &primary),
            ])
            .await?;
        assert_eq!(cache.get(&key(4)).await?, Some(primary), "the last entry is the newest and stays");
        assert_eq!(cache.get(&key(1)).await?, None);
        assert_eq!(cache.get(&key(2)).await?, None);
        assert_eq!(cache.get(&key(3)).await?, Some(c3), "10 bytes: the primary and the newest companion fit");
        Ok(())
    }

    #[tokio::test]
    async fn put_many_fails_without_staging_and_leaves_nothing() -> TestResult {
        let dir = tempfile::tempdir()?;
        let cache = open(dir.path()).await?;
        tokio::fs::remove_dir_all(dir.path().join("thumbnail").join(STAGING_DIR_NAME)).await?;
        assert!(cache.put_many(&[(&key(1), CacheBucket::Thumbnail, &image(3, None))]).await.is_err());
        assert!(!cache.contains(&key(1)).await?);
        Ok(())
    }

    #[tokio::test]
    async fn evicts_least_recently_used() -> TestResult {
        let dir = tempfile::tempdir()?;
        let cache = open(dir.path()).await?;
        put(&cache, 1, CacheBucket::Thumbnail, image(4, None)).await?;
        put(&cache, 2, CacheBucket::Thumbnail, image(4, None)).await?;

        // Reading 1 makes 2 the least recently used.
        assert!(cache.get(&key(1)).await?.is_some());
        put(&cache, 3, CacheBucket::Thumbnail, image(4, None)).await?;

        assert!(cache.get(&key(1)).await?.is_some());
        assert_eq!(cache.get(&key(2)).await?, None, "the bucket holds 10 bytes");
        assert!(cache.get(&key(3)).await?.is_some());
        Ok(())
    }

    #[tokio::test]
    async fn buckets_do_not_evict_each_other() -> TestResult {
        let dir = tempfile::tempdir()?;
        let cache = open(dir.path()).await?;
        put(&cache, 1, CacheBucket::Thumbnail, image(8, None)).await?;
        // The display bucket holds 100 bytes, so the first of eleven images of 10 bytes is evicted.
        for seed in 10..21 {
            put(&cache, seed, CacheBucket::Display, image(10, None)).await?;
        }

        assert!(cache.get(&key(1)).await?.is_some(), "display images do not evict a thumbnail");
        assert_eq!(cache.get(&key(10)).await?, None);
        assert!(cache.get(&key(20)).await?.is_some());
        Ok(())
    }

    #[tokio::test]
    async fn reconciles_leftovers_on_open() -> TestResult {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("thumbnail");
        let cache = open(dir.path()).await?;
        put(&cache, 1, CacheBucket::Thumbnail, image(4, None)).await?;
        put(&cache, 2, CacheBucket::Thumbnail, image(4, None)).await?;
        let stale_file = cache.file_path(&key(2));
        drop(cache);

        // What an interrupted store leaves behind: a staged file, a file without an index row, and an index row without its file.
        std::fs::write(root.join("staging/partial"), b"partial")?;
        std::fs::create_dir_all(root.join("files/ff"))?;
        let orphan = root.join("files/ff").join(key(0xff).hex());
        std::fs::write(&orphan, b"orphan")?;
        std::fs::remove_file(&stale_file)?;

        let cache = open(dir.path()).await?;
        assert_eq!(std::fs::read_dir(root.join("staging"))?.count(), 0);
        assert!(!orphan.exists());
        assert_eq!(cache.get(&key(2)).await?, None, "an index row without its file is removed");
        assert!(cache.get(&key(1)).await?.is_some());
        Ok(())
    }

    #[tokio::test]
    async fn recreates_a_broken_cache() -> TestResult {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("thumbnail");
        std::fs::create_dir_all(&root)?;
        std::fs::write(root.join("cache.sqlite3"), b"this is not a sqlite database")?;

        let cache = open(dir.path()).await?;
        assert!(put(&cache, 1, CacheBucket::Thumbnail, image(4, None)).await?);
        assert!(cache.get(&key(1)).await?.is_some());
        Ok(())
    }

    #[tokio::test]
    async fn read_recency_is_flushed_after_the_delay() -> TestResult {
        let dir = tempfile::tempdir()?;
        let cache = ThumbnailCache::open(dir.path(), OPTIONS).await?;
        put(&cache, 1, CacheBucket::Thumbnail, image(4, None)).await?;
        let before = cache.repo.latest_access().await?;

        assert!(cache.get(&key(1)).await?.is_some());
        assert_eq!(cache.repo.latest_access().await?, before, "a read does not wait for the index to be written");

        let flushed = async {
            while cache.repo.latest_access().await? <= before {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            TestResult::Ok(())
        };
        tokio::time::timeout(Duration::from_secs(30), flushed).await?
    }
}
