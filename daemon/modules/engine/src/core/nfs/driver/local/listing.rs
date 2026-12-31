use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use tokio_util::sync::CancellationToken;

use crate::core::work::{IoPools, IoScope, WorkPermit};
use crate::{
    core::nfs::SymlinkPolicy,
    model::{FsEntry, FsEntryDetail, FsEntryKind, FsEntrySummary},
    prelude::*,
};

use super::{ArchiveFormat, FileStorageLocal};

pub(super) type LocalDirectory = Arc<Mutex<std::fs::ReadDir>>;

pub(super) struct LocalListingRuntime {
    io_pools: Arc<IoPools>,
    reader: Arc<dyn LocalEntryReader>,
}

pub(super) struct LocalListingBatch {
    pub entries: Vec<FsEntry>,
    pub metadata_sec: f64,
}

struct LocalListedEntry {
    entry: FsEntry,
    metadata_sec: f64,
}

/// Reads the attributes of one path from the OS.
trait LocalEntryReader: Send + Sync {
    fn read(&self, path: &Path, symlink: SymlinkPolicy) -> Result<LocalListedEntry>;
}

struct MetadataReader;

impl LocalEntryReader for MetadataReader {
    fn read(&self, path: &Path, symlink: SymlinkPolicy) -> Result<LocalListedEntry> {
        let text = FileStorageLocal::to_utf8(path)?;
        let started = Instant::now();
        let meta = match symlink {
            SymlinkPolicy::Follow => std::fs::metadata(path),
            SymlinkPolicy::NoFollow => std::fs::symlink_metadata(path),
        }
        .map_err(|e| FileStorageLocal::io_error(e, &text))?;
        let metadata_sec = started.elapsed().as_secs_f64();
        let detail = if meta.is_symlink() {
            let target = std::fs::read_link(path).map_err(|e| FileStorageLocal::io_error(e, &text))?;
            let target = FileStorageLocal::to_utf8(&target)?;
            let target_kind = match std::fs::metadata(path) {
                Ok(meta) if meta.is_dir() => Some(FsEntryKind::Dir),
                Ok(meta) if meta.is_file() => Some(FsEntryKind::File),
                _ => None,
            };
            FsEntryDetail::Link {
                target: Some(target),
                target_kind,
            }
        } else {
            FileStorageLocal::to_file_or_dir_detail(&meta, &text)?
        };
        Ok(LocalListedEntry {
            entry: FsEntry {
                path: text,
                meta: FileStorageLocal::to_fs_metadata(&meta),
                detail,
            },
            metadata_sec,
        })
    }
}

impl LocalListingRuntime {
    pub const BATCH_SIZE: usize = 64;
    pub const PARALLEL_BATCHES: usize = 2;

    pub fn new(io_pools: Arc<IoPools>) -> Self {
        Self {
            io_pools,
            reader: Arc::new(MetadataReader),
        }
    }

    /// 一覧の stream の受付枠を、`io` の段で取る。
    pub async fn enter<'a>(&self, io: IoScope<'a>) -> Result<WorkPermit<'a>> {
        self.io_pools.streams().acquire(io).await
    }

    /// Reads one entry in a pool of its own, so that it never waits behind the batches of a listing.
    pub async fn read_entry(&self, path: &str, symlink: SymlinkPolicy, io: IoScope<'_>) -> Result<FsEntry> {
        let (reader, path) = (self.reader.clone(), PathBuf::from(path));
        self.io_pools
            .entries()
            .acquire(io)
            .await?
            .run_blocking(move || Ok(reader.read(&path, symlink)?.entry))
            .await?
    }

    pub async fn open_directory(&self, path: PathBuf, cancellation: CancellationToken, io: IoScope<'_>) -> Result<LocalDirectory> {
        self.io_pools
            .files()
            .acquire(io)
            .await?
            .run_blocking(move || {
                if cancellation.is_cancelled() {
                    return Err(Error::new(ErrorKind::Cancelled));
                }
                let reader = std::fs::read_dir(&path).map_err(|error| FileStorageLocal::io_error(error, &path.to_string_lossy()))?;
                Ok(Arc::new(Mutex::new(reader)))
            })
            .await?
    }

    pub async fn read_paths(&self, directory: LocalDirectory, cancellation: CancellationToken, io: IoScope<'_>) -> Result<Vec<PathBuf>> {
        self.io_pools
            .files()
            .acquire(io)
            .await?
            .run_blocking(move || {
                let mut reader = directory.lock();
                let mut paths = Vec::with_capacity(Self::BATCH_SIZE);
                for _ in 0..Self::BATCH_SIZE {
                    if cancellation.is_cancelled() {
                        return Err(Error::new(ErrorKind::Cancelled));
                    }
                    let Some(entry) = reader.next() else {
                        break;
                    };
                    paths.push(entry?.path());
                }
                Ok(paths)
            })
            .await?
    }

    pub async fn read_summaries(&self, directory: LocalDirectory, cancellation: CancellationToken, io: IoScope<'_>) -> Result<Vec<FsEntrySummary>> {
        self.io_pools
            .files()
            .acquire(io)
            .await?
            .run_blocking(move || {
                let mut reader = directory.lock();
                let mut entries = Vec::with_capacity(Self::BATCH_SIZE);
                for _ in 0..Self::BATCH_SIZE {
                    if cancellation.is_cancelled() {
                        return Err(Error::new(ErrorKind::Cancelled));
                    }
                    let Some(item) = reader.next() else {
                        break;
                    };
                    let item = item?;
                    let path = FileStorageLocal::to_utf8(&item.path())?;
                    // std は列挙時の種別を使い、必要な環境では属性照会へフォールバックする。
                    // 参照先の metadata は読まない。種別取得のための追加 syscall 数は OS に依存する。
                    let kind = item.file_type().map_err(|error| FileStorageLocal::io_error(error, &path))?;
                    let kind = if kind.is_dir() {
                        FsEntryKind::Dir
                    } else if kind.is_file() {
                        FsEntryKind::File
                    } else if kind.is_symlink() {
                        FsEntryKind::Link
                    } else {
                        return Err(Error::new(ErrorKind::UnsupportedType).with_internal_message(format!("unsupported entry: {path}")));
                    };
                    entries.push(FsEntrySummary {
                        archive: kind == FsEntryKind::File && ArchiveFormat::supports_path(&path),
                        path,
                        kind,
                    });
                }
                Ok(entries)
            })
            .await?
    }

    pub async fn read_batch(&self, paths: Vec<PathBuf>, cancellation: CancellationToken, io: IoScope<'_>) -> Result<LocalListingBatch> {
        let reader = self.reader.clone();
        self.io_pools
            .files()
            .acquire(io)
            .await?
            .run_blocking(move || {
                let mut entries = Vec::with_capacity(paths.len());
                let mut metadata_sec = 0.0;
                for path in paths {
                    if cancellation.is_cancelled() {
                        return Err(Error::new(ErrorKind::Cancelled));
                    }
                    let listed = reader.read(&path, SymlinkPolicy::NoFollow)?;
                    entries.push(listed.entry);
                    metadata_sec += listed.metadata_sec;
                }
                Ok(LocalListingBatch { entries, metadata_sec })
            })
            .await?
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Condvar, Mutex as StdMutex,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::Duration;

    use futures::StreamExt as _;
    use rand::{SeedableRng as _, rngs::ChaCha20Rng};
    use testresult::TestResult;

    use omnius_core_base::{clock::ClockUtc, tsid::TsidProviderImpl};

    use crate::core::{
        nfs::driver::FileStorageDriver,
        work::{IoPool, WorkClass},
    };

    use super::*;

    /// Turns a wait that would never end into a failure of the test.
    const HANG: Duration = Duration::from_secs(30);

    /// Reads the real attributes after it is released, and counts its calls.
    struct BlockedReader {
        entered: tokio::sync::mpsc::UnboundedSender<()>,
        released: StdMutex<bool>,
        release_signal: Condvar,
        calls: AtomicUsize,
    }

    impl BlockedReader {
        fn new() -> (Arc<Self>, tokio::sync::mpsc::UnboundedReceiver<()>) {
            let (entered, receiver) = tokio::sync::mpsc::unbounded_channel();
            let reader = Self {
                entered,
                released: StdMutex::new(false),
                release_signal: Condvar::new(),
                calls: AtomicUsize::new(0),
            };
            (Arc::new(reader), receiver)
        }

        fn release(&self) {
            *self.released.lock().unwrap() = true;
            self.release_signal.notify_all();
        }
    }

    impl LocalEntryReader for BlockedReader {
        fn read(&self, path: &Path, symlink: SymlinkPolicy) -> Result<LocalListedEntry> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let _ = self.entered.send(());
            let _released = self.release_signal.wait_while(self.released.lock().unwrap(), |released| !*released).unwrap();
            MetadataReader.read(path, symlink)
        }
    }

    /// Lets the blocked thread end when a test fails.
    struct ReleaseOnDrop(Arc<BlockedReader>);

    impl Drop for ReleaseOnDrop {
        fn drop(&mut self) {
            self.0.release();
        }
    }

    fn runtime(reader: Arc<BlockedReader>) -> Arc<LocalListingRuntime> {
        Arc::new(LocalListingRuntime {
            io_pools: Arc::new(IoPools::default()),
            reader,
        })
    }

    fn driver(io_pools: Arc<IoPools>) -> FileStorageLocal {
        FileStorageLocal::new(Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16))), io_pools)
    }

    /// Takes every slot of the pool that the foreground can use.
    fn fill(pool: &IoPool) -> Vec<WorkPermit<'static>> {
        std::iter::from_fn(|| pool.try_acquire(IoScope::detached(WorkClass::Foreground))).collect()
    }

    /// Concurrency: the number of threads that a listing blocks on the disk is bounded over all requests.
    #[tokio::test]
    async fn every_read_waits_for_a_slot_of_the_shared_pool() -> TestResult {
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("file.zip"), b"")?;
        let runtime = LocalListingRuntime::new(Arc::new(IoPools::default()));
        let open = || runtime.open_directory(dir.path().to_path_buf(), CancellationToken::new(), IoScope::detached(WorkClass::Foreground));
        let (for_paths, for_summaries) = (open().await?, open().await?);

        let held = fill(runtime.io_pools.files());
        let mut directory = Box::pin(open());
        let mut paths = Box::pin(runtime.read_paths(for_paths, CancellationToken::new(), IoScope::detached(WorkClass::Foreground)));
        let mut summaries = Box::pin(runtime.read_summaries(for_summaries, CancellationToken::new(), IoScope::detached(WorkClass::Foreground)));
        let mut details = Box::pin(runtime.read_batch(vec![dir.path().join("file.zip")], CancellationToken::new(), IoScope::detached(WorkClass::Foreground)));
        assert!(futures::poll!(&mut directory).is_pending(), "open_directory");
        assert!(futures::poll!(&mut paths).is_pending(), "read_paths");
        assert!(futures::poll!(&mut summaries).is_pending(), "read_summaries");
        assert!(futures::poll!(&mut details).is_pending(), "read_batch");

        drop(held);
        let (directory, paths, summaries, details) = tokio::time::timeout(HANG, async { tokio::join!(directory, paths, summaries, details) }).await?;
        directory?;
        assert_eq!(paths?, [dir.path().join("file.zip")]);
        assert!(summaries?[0].archive);
        assert_eq!(details?.entries.len(), 1);
        Ok(())
    }

    /// Concurrency: a batch of a listing can hold its slot for as long as 64 reads take, and somebody waits for this one entry.
    #[tokio::test]
    async fn a_read_of_one_entry_waits_for_other_entries_and_not_for_a_listing() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().to_str().unwrap();
        let io_pools = Arc::new(IoPools::default());
        let driver = driver(io_pools.clone());
        let _listings = fill(io_pools.files());
        for symlink in [SymlinkPolicy::Follow, SymlinkPolicy::NoFollow] {
            let held = fill(io_pools.entries());
            let mut entry = driver.get_entry(path, symlink, IoScope::detached(WorkClass::Foreground));
            assert!(futures::poll!(&mut entry).is_pending(), "{symlink:?}");
            drop(held);
            assert!(tokio::time::timeout(HANG, entry).await??.is_dir());
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_summary_reads_no_attributes() -> TestResult {
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("file.zip"), b"")?;
        let (reader, _entered) = BlockedReader::new();
        reader.release();
        let runtime = runtime(reader.clone());
        let directory = runtime
            .open_directory(dir.path().to_path_buf(), CancellationToken::new(), IoScope::detached(WorkClass::Foreground))
            .await?;
        let summaries = runtime
            .read_summaries(directory, CancellationToken::new(), IoScope::detached(WorkClass::Foreground))
            .await?;
        assert_eq!(summaries.len(), 1);
        assert_eq!(reader.calls.load(Ordering::SeqCst), 0);
        Ok(())
    }

    #[tokio::test]
    async fn a_listing_waits_for_a_slot_of_the_streams() -> TestResult {
        let runtime = LocalListingRuntime::new(Arc::new(IoPools::default()));
        let held = fill(runtime.io_pools.streams());
        let next = runtime.enter(IoScope::detached(WorkClass::Foreground));
        tokio::pin!(next);
        assert!(futures::poll!(&mut next).is_pending());
        drop(held);
        tokio::time::timeout(HANG, next).await??;
        Ok(())
    }

    #[tokio::test]
    async fn a_listing_stream_reads_in_the_class_it_was_created_with() -> TestResult {
        let dir = tempfile::tempdir()?;
        let io_pools = Arc::new(IoPools::default());
        let driver = driver(io_pools.clone());
        let held = io_pools.files().acquire(IoScope::detached(WorkClass::Background)).await?;
        let mut stream = driver.find_entries(dir.path().to_str().unwrap(), false, IoScope::detached(WorkClass::Background)).await?;
        let item = stream.next();
        tokio::pin!(item);
        assert!(futures::poll!(&mut item).is_pending());
        drop(held);
        assert!(tokio::time::timeout(HANG, item).await?.is_none());
        Ok(())
    }

    /// Concurrency: a cancelled batch must not keep its slot for the rest of its paths.
    #[tokio::test]
    async fn cancellation_stops_the_rest_of_a_batch() -> TestResult {
        let (reader, mut entered) = BlockedReader::new();
        let _release = ReleaseOnDrop(reader.clone());
        let runtime = runtime(reader.clone());
        let cancellation = CancellationToken::new();
        let task_cancellation = cancellation.clone();
        let dir = tempfile::tempdir()?;
        let paths = vec![dir.path().to_path_buf(); LocalListingRuntime::BATCH_SIZE];
        let job = tokio::spawn(async move { runtime.read_batch(paths, task_cancellation, IoScope::detached(WorkClass::Foreground)).await });
        tokio::time::timeout(HANG, entered.recv()).await?.unwrap();
        cancellation.cancel();
        reader.release();
        assert_eq!(tokio::time::timeout(HANG, job).await??.err().unwrap().kind(), &ErrorKind::Cancelled);
        assert_eq!(reader.calls.load(Ordering::SeqCst), 1);
        Ok(())
    }

    /// Concurrency: a stream reads ahead, and must not go on when nobody waits for it.
    #[tokio::test]
    async fn dropping_a_stream_cancels_the_reads_ahead() -> TestResult {
        let dir = tempfile::tempdir()?;
        for i in 0..LocalListingRuntime::BATCH_SIZE * LocalListingRuntime::PARALLEL_BATCHES {
            std::fs::write(dir.path().join(i.to_string()), b"")?;
        }
        let (reader, mut entered) = BlockedReader::new();
        let _release = ReleaseOnDrop(reader.clone());
        let runtime = runtime(reader.clone());
        let slots = fill(runtime.io_pools.files()).len();
        let mut driver = driver(runtime.io_pools.clone());
        driver.listing = runtime.clone();
        let mut stream = driver.find_entries(dir.path().to_str().unwrap(), false, IoScope::detached(WorkClass::Foreground)).await?;
        tokio::select! {
            result = stream.next() => panic!("the stream returned before the release: {}", result.is_some()),
            entered = tokio::time::timeout(HANG, entered.recv()) => assert!(entered?.is_some()),
        }
        drop(stream);
        reader.release();

        // Every slot comes back only after the running reads end.
        let mut permits = Vec::new();
        for _ in 0..slots {
            permits.push(tokio::time::timeout(HANG, runtime.io_pools.files().acquire(IoScope::detached(WorkClass::Foreground))).await??);
        }
        assert!(reader.calls.load(Ordering::SeqCst) <= LocalListingRuntime::PARALLEL_BATCHES);
        Ok(())
    }
}
