use std::{
    io::Write,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use jiff::Timestamp;
use ring::digest::{SHA256, digest};
use tokio::sync::{Mutex as AsyncMutex, mpsc};
use tracing::Instrument as _;

use omnius_core_base::clock::Clock;

use crate::{
    core::work::{IoPools, IoScope, WorkClass},
    perf_span,
    prelude::*,
    service::listing::{ListingConfig, ListingInvalidation},
};
use repo::{StoredPayload, SummaryLimits, SummaryRepo, SummaryRow};

use super::{SummaryEpochs, SummaryKey, SummarySnapshot};

mod repo;

/// The largest JSON of one summary that is stored or read.
const MAX_PAYLOAD: usize = 64 * 1024 * 1024;

/// Applies the limit while the JSON is generated, so that a large listing does not fill the memory first.
struct PayloadWriter {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for PayloadWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(std::io::Error::other("summary payload exceeds capacity"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

enum PendingWrite {
    Save { snapshot: Arc<SummarySnapshot>, epoch: u64 },
    Touch { key: SummaryKey, epoch: u64 },
}

struct PersistenceState {
    io_pools: Arc<IoPools>,
    repo: SummaryRepo,
    usable: AtomicBool,
    config: ListingConfig,
    clock: Arc<dyn Clock + Send + Sync>,
    epochs: Arc<SummaryEpochs>,
    /// Held by every write, so that a save which has checked its epoch ends before an invalidation of that epoch deletes rows.
    gate: AsyncMutex<()>,
}

/// Owns one writer and one place in its queue. A write that finds the place taken is skipped, because a summary can be made again.
pub(super) struct SummaryPersistence {
    state: Arc<PersistenceState>,
    writer: mpsc::Sender<PendingWrite>,
}

impl SummaryPersistence {
    pub async fn open(dir: &Path, config: ListingConfig, clock: Arc<dyn Clock + Send + Sync>, epochs: Arc<SummaryEpochs>, io_pools: Arc<IoPools>) -> Option<Self> {
        let repo = match SummaryRepo::open(dir.join("summary.db")).await {
            Ok(repo) => repo,
            Err(error) => {
                warn!(?error, "summary index unavailable; using directory scan");
                return None;
            }
        };
        let state = Arc::new(PersistenceState {
            io_pools,
            repo,
            usable: AtomicBool::new(true),
            config,
            clock,
            epochs,
            gate: AsyncMutex::new(()),
        });
        if let Err(error) = state.repo.trim(state.limits()).await {
            state.disable(&error).await;
            return None;
        }
        let (writer, mut receiver) = mpsc::channel(1);
        let weak = Arc::downgrade(&state);
        tokio::spawn(async move {
            while let Some(job) = receiver.recv().await {
                let Some(state) = weak.upgrade() else {
                    break;
                };
                if let Err(error) = state.write(job).await {
                    state.disable(&error).await;
                }
            }
        });
        Some(Self { state, writer })
    }

    pub fn save(&self, snapshot: Arc<SummarySnapshot>, epoch: u64) -> bool {
        self.state.usable.load(Ordering::Acquire)
            && snapshot.fresh(&snapshot.version, self.state.clock.now(), &self.state.config)
            && snapshot.data.entries.len().max(1) <= self.state.config.snapshot_capacity_entries
            && self.writer.try_send(PendingWrite::Save { snapshot, epoch }).is_ok()
    }

    pub fn touch(&self, key: SummaryKey, epoch: u64) {
        if self.state.usable.load(Ordering::Acquire) {
            let _ = self.writer.try_send(PendingWrite::Touch { key, epoch });
        }
    }

    pub async fn load(&self, key: &SummaryKey, version: &Option<String>, now: Timestamp) -> Option<SummarySnapshot> {
        if version.is_none() || !self.state.usable.load(Ordering::Acquire) {
            return None;
        }
        match self.state.load(key, version, now).await {
            Ok(value) => value,
            Err(error) => {
                self.state.disable(&error).await;
                None
            }
        }
    }

    pub async fn invalidate(&self, invalidation: &ListingInvalidation) {
        if !self.state.usable.load(Ordering::Acquire) {
            return;
        }
        let _gate = self.state.gate.lock().await;
        if let Err(error) = self.state.repo.delete_affected(invalidation).await {
            self.state.disable(&error).await;
        }
    }
}

impl PersistenceState {
    async fn disable(&self, error: &Error) {
        if self.usable.swap(false, Ordering::AcqRel) {
            warn!(?error, "summary persistence disabled; using directory scan");
            // An invalidation that failed would leave stale rows to the next run.
            if let Err(error) = self.repo.discard().await {
                warn!(?error, "cannot remove derived summary index");
            }
        }
    }

    fn limits(&self) -> SummaryLimits {
        SummaryLimits {
            entries: self.config.snapshot_capacity_entries as i64,
            payload_bytes: self.config.summary_index_capacity_bytes.min(i64::MAX as u64) as i64,
        }
    }

    /// Whether a write that was queued at `epoch` still describes the library.
    fn is_current(&self, key: &SummaryKey, epoch: u64) -> bool {
        self.usable.load(Ordering::Acquire) && self.epochs.current(&key.library) == epoch
    }

    fn cache_key(key: &SummaryKey) -> Option<String> {
        serde_json::to_vec(key).ok().map(|bytes| hex::encode(digest(&SHA256, &bytes).as_ref()))
    }

    async fn load(&self, key: &SummaryKey, version: &Option<String>, now: Timestamp) -> Result<Option<SummarySnapshot>> {
        let Some(cache_key) = Self::cache_key(key) else {
            return Ok(None);
        };
        let limits = SummaryLimits {
            payload_bytes: self.limits().payload_bytes.min(MAX_PAYLOAD as i64),
            ..self.limits()
        };
        let Some(StoredPayload { payload, checksum }) = self.repo.find(&cache_key, limits).await? else {
            return Ok(None);
        };
        let expected_key = key.clone();
        let capacity = self.config.snapshot_capacity_entries;
        let snapshot = self
            .io_pools
            .files()
            .acquire(IoScope::detached(WorkClass::Foreground))
            .await?
            .run_blocking(move || -> Result<SummarySnapshot> {
                if hex::encode(digest(&SHA256, &payload).as_ref()) != checksum {
                    return Err(Error::new(ErrorKind::InvalidFormat).with_message("summary index checksum mismatch"));
                }
                let snapshot: SummarySnapshot =
                    serde_json::from_slice(&payload).map_err(|error| Error::from_error(error, ErrorKind::InvalidFormat).with_message("invalid summary index payload"))?;
                if snapshot.schema != 1 || snapshot.key != expected_key || !snapshot.data.valid_for(&expected_key) {
                    return Err(Error::new(ErrorKind::InvalidFormat).with_message("invalid summary index contents"));
                }
                Ok(snapshot)
            })
            .await
            .map_err(|error| error.with_message("cannot decode summary index"))??;
        if snapshot.data.entries.len().max(1) <= capacity && snapshot.fresh(version, now, &self.config) {
            Ok(Some(snapshot))
        } else {
            let _gate = self.gate.lock().await;
            self.repo.delete(&cache_key).await?;
            Ok(None)
        }
    }

    async fn write(&self, job: PendingWrite) -> Result<()> {
        match job {
            PendingWrite::Save { snapshot, epoch } => self.write_snapshot(snapshot, epoch).await,
            PendingWrite::Touch { key, epoch } => self.write_use(&key, epoch).await,
        }
    }

    async fn write_snapshot(&self, snapshot: Arc<SummarySnapshot>, epoch: u64) -> Result<()> {
        let key = &snapshot.key;
        if !self.is_current(key, epoch) {
            return Ok(());
        }
        let Some(cache_key) = Self::cache_key(key) else {
            return Ok(());
        };
        let Some(payload) = self.encode(snapshot.clone()).await? else {
            return Ok(());
        };

        let _background = self.io_pools.files().acquire(IoScope::detached(WorkClass::Background)).await?;
        let _gate = self.gate.lock().await;
        // The encoding and the waits take time, so what was checked before them is checked again.
        let now = self.clock.now();
        let entry_count = snapshot.data.entries.len();
        if !self.is_current(key, epoch)
            || snapshot.version.is_none()
            || !snapshot.fresh(&snapshot.version, now, &self.config)
            || entry_count.max(1) > self.config.snapshot_capacity_entries
        {
            return Ok(());
        }
        let row = SummaryRow {
            cache_key: &cache_key,
            library: &key.library,
            path: &key.path,
            payload: &payload,
            checksum: &hex::encode(digest(&SHA256, &payload).as_ref()),
            entry_count: entry_count.max(1) as i64,
            used_at: now.as_millisecond(),
        };
        self.repo.put(row, self.limits()).instrument(perf_span!("summary_persist", entry_count = entry_count)).await
    }

    async fn write_use(&self, key: &SummaryKey, epoch: u64) -> Result<()> {
        if !self.is_current(key, epoch) {
            return Ok(());
        }
        let Some(cache_key) = Self::cache_key(key) else {
            return Ok(());
        };

        let _background = self.io_pools.files().acquire(IoScope::detached(WorkClass::Background)).await?;
        let _gate = self.gate.lock().await;
        if !self.is_current(key, epoch) {
            return Ok(());
        }
        self.repo.set_used_at(&cache_key, self.clock.now().as_millisecond()).await
    }

    /// The JSON of the snapshot, or `None` when it is over the limit.
    async fn encode(&self, snapshot: Arc<SummarySnapshot>) -> Result<Option<Vec<u8>>> {
        let limit = self.config.summary_index_capacity_bytes.min(MAX_PAYLOAD as u64) as usize;
        self.io_pools
            .files()
            .acquire(IoScope::detached(WorkClass::Background))
            .await?
            .run_blocking(move || {
                let mut output = PayloadWriter {
                    bytes: Vec::with_capacity(limit.min(32768)),
                    limit,
                };
                serde_json::to_writer(&mut output, &*snapshot).ok().map(|()| output.bytes)
            })
            .await
            .map_err(|error| error.with_message("cannot encode summary index"))
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, time::Duration};

    use jiff::SignedDuration;
    use testresult::TestResult;

    use omnius_core_base::clock::FakeClockUtc;

    use crate::{
        model::{EntrySummary, EntryType},
        service::listing::{SnapshotVersion, SummaryData, SummaryIndex, SummaryOptions, summary::SummaryEntry},
    };

    use super::*;

    /// Turns a wait that would never end into a failure of the test.
    const HANG: Duration = Duration::from_secs(30);

    fn key(path: &str) -> SummaryKey {
        let options = SummaryOptions::from_query(&Default::default()).unwrap();
        SummaryKey::new("test", Path::new("/library"), path, &options).unwrap()
    }

    fn data(path: &str) -> SummaryData {
        SummaryData::new(vec![SummaryEntry {
            entry: EntrySummary::new(format!("{}/a", path.trim_end_matches('/')), "a", EntryType::File, false),
            normalized: "a".into(),
        }])
    }

    fn change() -> TestResult<ListingInvalidation> {
        let mut change = ListingInvalidation::default();
        change.include_entry("test", "/changed")?;
        Ok(change)
    }

    /// One state directory, which can be opened several times like by several runs of the program.
    struct Fixture {
        dir: tempfile::TempDir,
        clock: Arc<FakeClockUtc>,
        epochs: Arc<SummaryEpochs>,
    }

    impl Fixture {
        fn new() -> TestResult<Self> {
            Ok(Self {
                dir: tempfile::tempdir()?,
                clock: Arc::new(FakeClockUtc::new(Timestamp::now())),
                epochs: Arc::new(SummaryEpochs::default()),
            })
        }

        async fn open(&self, config: ListingConfig) -> Option<SummaryPersistence> {
            SummaryPersistence::open(self.dir.path(), config, self.clock.clone(), self.epochs.clone(), Arc::new(IoPools::default())).await
        }

        async fn index(&self) -> Arc<SummaryIndex> {
            SummaryIndex::open(Default::default(), self.clock.clone(), self.dir.path(), Arc::new(IoPools::default())).await
        }

        fn file(&self) -> PathBuf {
            self.dir.path().join("summary.db")
        }

        fn snapshot(&self, path: &str) -> SummarySnapshot {
            SummarySnapshot {
                schema: 1,
                id: uuid::Uuid::new_v4().to_string(),
                key: key(path),
                version: Some("test-version".into()),
                created_at: self.clock.now(),
                data: data(path),
            }
        }

        /// Saves a new snapshot of `path`, waits until it is stored, and moves the clock, so that the snapshots differ in their last use.
        async fn store(&self, persistence: &SummaryPersistence, path: &str) {
            assert!(persistence.save(Arc::new(self.snapshot(path)), 0));
            written(persistence).await;
            self.clock.advance(Duration::from_secs(1));
        }

        async fn is_stored(&self, persistence: &SummaryPersistence, path: &str) -> bool {
            persistence.load(&key(path), &Some("test-version".into()), self.clock.now()).await.is_some()
        }
    }

    /// Waits until the writer has finished every write queued before.
    async fn written(persistence: &SummaryPersistence) {
        // The writer drops a write of another epoch, and takes it out of the queue of one only after the write before it.
        let ignored = PendingWrite::Touch { key: key("/"), epoch: u64::MAX };
        let finished = tokio::time::timeout(HANG, async { persistence.writer.send(ignored).await.is_ok() && persistence.writer.reserve().await.is_ok() });
        assert_eq!(finished.await, Ok(true), "the writer goes on");
    }

    /// Compatibility: a later run of the program reads what an earlier one stored.
    #[tokio::test]
    async fn a_restart_reuses_a_stored_summary_until_the_folder_changes() -> TestResult {
        let fixture = Fixture::new()?;
        let version = Some(SnapshotVersion::Local(Some(fixture.clock.now() - SignedDuration::from_secs(10))));
        let first = fixture.index().await;
        let initial = first.get_or_scan(key("/"), version.clone(), || async { Ok(data("/")) }).await?;
        written(first.persistence.as_ref().unwrap()).await;
        drop(first);

        let second = fixture.index().await;
        let reused = second.get_or_scan(key("/"), version.clone(), || async { panic!("a stored summary must be used") }).await?;
        assert_eq!(initial.id, reused.id);
        second.invalidate(&change()?).await;
        drop(second);

        let rebuilt = fixture.index().await.get_or_scan(key("/"), version, || async { Ok(data("/")) }).await?;
        assert_ne!(initial.id, rebuilt.id);
        Ok(())
    }

    #[tokio::test]
    async fn loads_only_a_summary_of_the_same_folder_and_version_within_the_age_limit() -> TestResult {
        let fixture = Fixture::new()?;
        let config = ListingConfig {
            snapshot_max_age_secs: 5,
            ..Default::default()
        };
        let persistence = fixture.open(config).await.unwrap();
        fixture.store(&persistence, "/").await;
        let mut other_root = key("/");
        other_root.root = PathBuf::from("/other");
        for (key, version, found) in [
            (key("/"), Some("test-version"), true),
            (key("/other"), Some("test-version"), false),
            (other_root, Some("test-version"), false),
            (key("/"), Some("different-version"), false),
            (key("/"), None, false),
        ] {
            let loaded = persistence.load(&key, &version.map(String::from), fixture.clock.now()).await;
            assert_eq!(loaded.is_some(), found, "{:?} {} {version:?}", key.root, key.path);
            // A summary of another version is removed when it is read.
            if !fixture.is_stored(&persistence, "/").await {
                fixture.store(&persistence, "/").await;
            }
        }
        fixture.clock.advance(Duration::from_secs(5));
        assert!(!fixture.is_stored(&persistence, "/").await, "older than the limit");
        Ok(())
    }

    #[test]
    fn a_folder_whose_time_is_unknown_or_too_recent_has_no_version() {
        let now = Timestamp::now();
        for modified in [None, Some(now - SignedDuration::from_secs(1)), Some(now + SignedDuration::from_secs(1))] {
            assert!(SummaryIndex::version(&Some(SnapshotVersion::Local(modified)), now).is_none(), "{modified:?}");
        }
        assert!(SummaryIndex::version(&None, now).is_none());
    }

    /// Data corruption: a damaged row must not reach a listing, and the file must not survive to the next run.
    #[tokio::test]
    async fn a_row_with_a_wrong_checksum_removes_the_file() -> TestResult {
        let fixture = Fixture::new()?;
        let neighbor = fixture.dir.path().join("auth.db");
        std::fs::write(&neighbor, b"untouched")?;
        let persistence = fixture.open(Default::default()).await.unwrap();
        fixture.store(&persistence, "/").await;
        sqlx::query("UPDATE summaries SET checksum = 'bad'").execute(&persistence.state.repo.db).await?;
        assert!(!fixture.is_stored(&persistence, "/").await);
        assert!(!fixture.file().exists());
        assert_eq!(std::fs::read(neighbor)?, b"untouched");
        Ok(())
    }

    /// Compatibility: the file can be of another format or damaged.
    #[tokio::test]
    async fn a_file_that_cannot_be_used_is_replaced_at_startup() -> TestResult {
        let fixture = Fixture::new()?;
        let other_format = fixture.open(Default::default()).await.unwrap();
        fixture.store(&other_format, "/").await;
        sqlx::query("PRAGMA user_version = 999").execute(&other_format.state.repo.db).await?;
        other_format.state.repo.db.close().await;

        let replaced = fixture.open(Default::default()).await.unwrap();
        assert!(!fixture.is_stored(&replaced, "/").await, "another format");
        fixture.store(&replaced, "/").await;
        replaced.state.repo.db.close().await;

        std::fs::write(fixture.file(), b"not a SQLite database")?;
        let repaired = fixture.open(Default::default()).await.unwrap();
        assert!(!fixture.is_stored(&repaired, "/").await, "not a database");
        fixture.store(&repaired, "/").await;
        assert!(fixture.is_stored(&repaired, "/").await);
        Ok(())
    }

    /// Data corruption: rows of a file that cannot be written would stay after the folder changes.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_read_only_file_is_not_used() -> TestResult {
        use std::os::unix::fs::PermissionsExt as _;
        let fixture = Fixture::new()?;
        let persistence = fixture.open(Default::default()).await.unwrap();
        fixture.store(&persistence, "/").await;
        persistence.state.repo.db.close().await;
        std::fs::set_permissions(fixture.file(), std::fs::Permissions::from_mode(0o400))?;
        let reopened = fixture.open(Default::default()).await;
        std::fs::set_permissions(fixture.file(), std::fs::Permissions::from_mode(0o600))?;
        assert!(reopened.is_none());
        Ok(())
    }

    #[tokio::test]
    async fn the_entry_limit_removes_the_summaries_used_longest_ago() -> TestResult {
        let fixture = Fixture::new()?;
        let config = |snapshot_capacity_entries| ListingConfig {
            snapshot_capacity_entries,
            ..Default::default()
        };
        let persistence = fixture.open(config(2)).await.unwrap();
        fixture.store(&persistence, "/a").await;
        fixture.store(&persistence, "/b").await;
        persistence.touch(key("/a"), 0);
        written(&persistence).await;
        fixture.clock.advance(Duration::from_secs(1));
        fixture.store(&persistence, "/c").await;
        assert!(!fixture.is_stored(&persistence, "/b").await);
        assert!(fixture.is_stored(&persistence, "/a").await && fixture.is_stored(&persistence, "/c").await);

        let mut empty = fixture.snapshot("/empty");
        empty.data = SummaryData::new(vec![]);
        assert!(persistence.save(Arc::new(empty), 0));
        written(&persistence).await;
        assert!(!fixture.is_stored(&persistence, "/a").await, "a folder without an Entry counts as one");
        persistence.state.repo.db.close().await;

        let reduced = fixture.open(config(1)).await.unwrap();
        assert!(!fixture.is_stored(&reduced, "/c").await, "a smaller limit applies at startup");
        assert!(fixture.is_stored(&reduced, "/empty").await);
        Ok(())
    }

    #[tokio::test]
    async fn the_byte_limit_removes_the_summaries_used_longest_ago() -> TestResult {
        let fixture = Fixture::new()?;
        let config = ListingConfig {
            summary_index_capacity_bytes: serde_json::to_vec(&fixture.snapshot("/a"))?.len() as u64 + 16,
            ..Default::default()
        };
        let persistence = fixture.open(config).await.unwrap();
        fixture.store(&persistence, "/a").await;
        fixture.store(&persistence, "/b").await;
        assert!(!fixture.is_stored(&persistence, "/a").await);
        assert!(fixture.is_stored(&persistence, "/b").await);
        Ok(())
    }

    /// Concurrency: a write that was queued before a change must not restore what the change removed.
    #[tokio::test]
    async fn queued_writes_are_bounded_and_do_not_outlive_a_change() -> TestResult {
        let fixture = Fixture::new()?;
        let persistence = fixture.open(Default::default()).await.unwrap();
        let save = |epoch| persistence.save(Arc::new(fixture.snapshot("/")), epoch);
        let gate = persistence.state.gate.lock().await;
        assert!(save(0));
        // A free place in the queue means that the writer has taken the first write.
        drop(tokio::time::timeout(HANG, persistence.writer.reserve()).await??);
        assert!(save(0), "one write waits behind the running one");
        assert!(!save(0), "and another one is dropped");

        fixture.epochs.advance(&change()?);
        drop(gate);
        persistence.invalidate(&change()?).await;
        written(&persistence).await;
        assert!(!fixture.is_stored(&persistence, "/").await);

        assert!(save(1));
        written(&persistence).await;
        assert!(fixture.is_stored(&persistence, "/").await);
        Ok(())
    }

    #[tokio::test]
    async fn refuses_a_snapshot_without_a_version_or_over_the_limit() -> TestResult {
        let fixture = Fixture::new()?;
        let config = ListingConfig {
            snapshot_capacity_entries: 1,
            ..Default::default()
        };
        let persistence = fixture.open(config).await.unwrap();
        let mut unknown = fixture.snapshot("/");
        unknown.version = None;
        assert!(!persistence.save(Arc::new(unknown), 0));
        let mut oversized = fixture.snapshot("/");
        oversized.data.entries.push(oversized.data.entries[0].clone());
        assert!(!persistence.save(Arc::new(oversized), 0));
        Ok(())
    }

    /// Data corruption: a payload can be valid JSON and still name positions or paths outside its folder.
    #[test]
    fn stored_data_with_an_invalid_position_or_path_is_invalid() {
        type Corrupt = fn(&mut SummaryData);

        assert!(data("/").valid_for(&key("/")));
        assert!(!data("/").valid_for(&key("/elsewhere")), "another folder");
        let cases: [(&str, Corrupt); 3] = [
            ("position", |data| data.name_order[0] = usize::MAX),
            ("path", |data| data.entries[0].entry.path = "/../escape".into()),
            ("normalized name", |data| data.entries[0].normalized = "different".into()),
        ];
        for (name, corrupt) in cases {
            let mut data = data("/");
            corrupt(&mut data);
            assert!(!data.valid_for(&key("/")), "{name}");
        }
    }
}
