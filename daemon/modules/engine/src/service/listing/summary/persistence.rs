use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use jiff::Timestamp;
use ring::digest::{SHA256, digest};
use sqlx::{
    Row as _, SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
use tokio::sync::{Mutex as AsyncMutex, mpsc};
use tracing::Instrument as _;

use omnius_core_base::clock::Clock;

use crate::{
    perf_span,
    service::{WorkBudget, WorkClass},
};
use crate::{prelude::*, service::listing::ListingConfig, service::listing::ListingInvalidation};

use super::{SummaryEpochs, SummaryKey, SummarySnapshot};

const MAX_PAYLOAD: usize = 64 * 1024 * 1024;
const FORMAT_VERSION: i64 = 1;

/// JSON の生成中にも上限を守り、大きい一覧で無制限の一時 Vec を作らない。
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
    budget: Arc<WorkBudget>,
    pool: SqlitePool,
    file: PathBuf,
    usable: AtomicBool,
    config: ListingConfig,
    clock: Arc<dyn Clock + Send + Sync>,
    epochs: Arc<SummaryEpochs>,
    gate: AsyncMutex<()>,
}

/// 1 本の writer と待機 1 件だけを所有する。満杯なら派生状態の保存を省略する。
pub(super) struct SummaryPersistence {
    state: Arc<PersistenceState>,
    writer: mpsc::Sender<PendingWrite>,
}

impl SummaryPersistence {
    pub async fn open(dir: &Path, config: ListingConfig, clock: Arc<dyn Clock + Send + Sync>, epochs: Arc<SummaryEpochs>, budget: Arc<WorkBudget>) -> Option<Self> {
        let file = dir.join("summary.db");
        let pool = match PersistenceState::connect(dir, &file).await {
            Ok(pool) => pool,
            Err(error) => {
                warn!(?error, "summary index unavailable; using directory scan");
                return None;
            }
        };
        let state = Arc::new(PersistenceState {
            budget,
            pool,
            file,
            usable: AtomicBool::new(true),
            config,
            clock,
            epochs,
            gate: AsyncMutex::new(()),
        });
        let initialized = async {
            let mut transaction = state.pool.begin().await?;
            state.trim(&mut transaction).await?;
            transaction.commit().await?;
            Ok::<_, Error>(())
        }
        .await;
        if let Err(error) = initialized {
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
        let result = async {
            let _gate = self.state.gate.lock().await;
            let mut transaction = self.state.pool.begin().await?;
            for library in invalidation.entries().keys() {
                let rows = sqlx::query("SELECT cache_key, path FROM summaries WHERE library = ?")
                    .bind(library)
                    .fetch_all(&mut *transaction)
                    .await?;
                for row in rows {
                    let path: String = row.try_get("path")?;
                    if invalidation.affects(library, &path) {
                        let key: String = row.try_get("cache_key")?;
                        sqlx::query("DELETE FROM summaries WHERE cache_key = ?").bind(key).execute(&mut *transaction).await?;
                    }
                }
            }
            transaction.commit().await?;
            Ok::<_, Error>(())
        }
        .await;
        if let Err(error) = result {
            self.state.disable(&error).await;
        }
    }
}

impl PersistenceState {
    fn sql_error(error: sqlx::Error) -> Error {
        let corrupt = matches!(&error, sqlx::Error::Database(error) if error.code().and_then(|code| code.parse::<i32>().ok()).is_some_and(|code| matches!(code & 255, 11 | 26)));
        Error::from_error(error, if corrupt { ErrorKind::InvalidFormat } else { ErrorKind::DatabaseError })
    }

    async fn connect(dir: &Path, file: &Path) -> Result<SqlitePool> {
        tokio::fs::create_dir_all(dir).await?;
        match Self::connect_once(file).await {
            Ok(pool) => Ok(pool),
            Err(error) if *error.kind() == ErrorKind::InvalidFormat => {
                warn!(?error, "discarding invalid derived summary index");
                Self::remove_files(file).await?;
                Self::connect_once(file).await
            }
            Err(error) => Err(error),
        }
    }

    async fn connect_once(file: &Path) -> Result<SqlitePool> {
        let options = SqliteConnectOptions::new().filename(file).create_if_missing(true).journal_mode(SqliteJournalMode::Wal);
        let pool = SqlitePoolOptions::new().max_connections(2).connect_with(options).await.map_err(Self::sql_error)?;
        let initialized = async {
            let result: String = sqlx::query_scalar("PRAGMA quick_check").fetch_one(&pool).await.map_err(Self::sql_error)?;
            if result != "ok" { return Err(Error::new(ErrorKind::InvalidFormat).with_message("summary index integrity check failed")); }
            let version: i64 = sqlx::query_scalar("PRAGMA user_version").fetch_one(&pool).await.map_err(Self::sql_error)?;
            if !matches!(version, 0 | FORMAT_VERSION) { return Err(Error::new(ErrorKind::InvalidFormat).with_message("unknown summary index format")); }
            sqlx::query("CREATE TABLE IF NOT EXISTS summaries (cache_key TEXT PRIMARY KEY, library TEXT NOT NULL, path TEXT NOT NULL, payload BLOB NOT NULL, checksum TEXT NOT NULL, entry_count INTEGER NOT NULL, used_at INTEGER NOT NULL)")
                .execute(&pool).await.map_err(Self::sql_error)?;
            sqlx::query("SELECT cache_key, library, path, payload, checksum, entry_count, used_at FROM summaries LIMIT 0").fetch_all(&pool).await
                .map_err(|error| Error::from_error(error, ErrorKind::InvalidFormat).with_message("unexpected summary index columns"))?;
            // 同じ DB が書き込み可能かも確認し、読めるだけの索引を次の変更後にも信頼しない。
            let mut transaction = pool.begin().await.map_err(Self::sql_error)?;
            sqlx::query("INSERT OR REPLACE INTO summaries VALUES ('write-check', '', '', x'', '', 0, 0)").execute(&mut *transaction).await.map_err(Self::sql_error)?;
            sqlx::query("DELETE FROM summaries WHERE cache_key = 'write-check'").execute(&mut *transaction).await.map_err(Self::sql_error)?;
            sqlx::query("PRAGMA user_version = 1").execute(&mut *transaction).await.map_err(Self::sql_error)?;
            transaction.commit().await.map_err(Self::sql_error)?;
            Ok::<_, Error>(())
        }.await;
        if let Err(error) = initialized {
            pool.close().await;
            return Err(error);
        }
        Ok(pool)
    }

    async fn remove_files(file: &Path) -> Result<()> {
        for suffix in ["", "-wal", "-shm"] {
            Self::remove_file(&PathBuf::from(format!("{}{suffix}", file.display()))).await?;
        }
        Ok(())
    }

    /// A connection that failed while opening closes its file on its own worker thread only after it is dropped,
    /// and Windows refuses to delete a file that is still open, so the removal waits a little for that close.
    async fn remove_file(path: &Path) -> Result<()> {
        const SHARING_VIOLATION: i32 = 32;
        const LAST_DELAY: Duration = Duration::from_secs(2);
        let mut delay = Duration::from_millis(10);
        loop {
            match tokio::fs::remove_file(path).await {
                Ok(()) => return Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(error) if cfg!(windows) && error.raw_os_error() == Some(SHARING_VIOLATION) && delay <= LAST_DELAY => {
                    tokio::time::sleep(delay).await;
                    delay *= 2;
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    async fn disable(&self, error: &Error) {
        if self.usable.swap(false, Ordering::AcqRel) {
            warn!(?error, "summary persistence disabled; using directory scan");
            // 閉じた後に専用 DB だけを捨て、失効に失敗した行を次回の起動へ残さない。
            self.pool.close().await;
            if let Err(error) = Self::remove_files(&self.file).await {
                warn!(?error, "cannot remove derived summary index");
            }
        }
    }

    fn key(key: &SummaryKey) -> Option<String> {
        serde_json::to_vec(key).ok().map(|bytes| hex::encode(digest(&SHA256, &bytes).as_ref()))
    }

    async fn load(&self, key: &SummaryKey, version: &Option<String>, now: Timestamp) -> Result<Option<SummarySnapshot>> {
        let Some(encoded_key) = Self::key(key) else {
            return Ok(None);
        };
        let row = sqlx::query("SELECT payload, checksum FROM summaries WHERE cache_key = ? AND length(payload) <= ? AND entry_count <= ?")
            .bind(&encoded_key)
            .bind(self.config.summary_index_capacity_bytes.min(MAX_PAYLOAD as u64) as i64)
            .bind(self.config.snapshot_capacity_entries as i64)
            .fetch_optional(&self.pool)
            .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let payload: Vec<u8> = row.try_get("payload")?;
        let checksum: String = row.try_get("checksum")?;
        let expected_key = key.clone();
        let capacity = self.config.snapshot_capacity_entries;
        let snapshot = self
            .budget
            .io()
            .ticket(WorkClass::Foreground)
            .acquire()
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
            sqlx::query("DELETE FROM summaries WHERE cache_key = ?").bind(encoded_key).execute(&self.pool).await?;
            Ok(None)
        }
    }

    async fn write(&self, job: PendingWrite) -> Result<()> {
        if !self.usable.load(Ordering::Acquire) {
            return Ok(());
        }
        let (key, epoch) = match &job {
            PendingWrite::Save { snapshot, epoch } => (&snapshot.key, *epoch),
            PendingWrite::Touch { key, epoch } => (key, *epoch),
        };
        if self.epochs.current(&key.library) != epoch {
            return Ok(());
        }
        let Some(encoded_key) = Self::key(key) else {
            return Ok(());
        };
        let Some(payload) = self.encode(&job).await? else {
            return Ok(());
        };
        let _background = self.budget.io().ticket(WorkClass::Background).acquire().await?;
        let _gate = self.gate.lock().await;
        if !self.usable.load(Ordering::Acquire) || self.epochs.current(&key.library) != epoch {
            return Ok(());
        }
        let now = self.clock.now().as_millisecond();
        match &job {
            PendingWrite::Save { snapshot, .. } => {
                if snapshot.version.is_none() || !snapshot.fresh(&snapshot.version, self.clock.now(), &self.config) {
                    return Ok(());
                }
                let cost = snapshot.data.entries.len().max(1);
                if cost > self.config.snapshot_capacity_entries {
                    return Ok(());
                }
                let checksum = hex::encode(digest(&SHA256, &payload).as_ref());
                let span = perf_span!("summary_persist", entry_count = snapshot.data.entries.len());
                async {
                    let mut transaction = self.pool.begin().await?;
                    sqlx::query("INSERT OR REPLACE INTO summaries (cache_key, library, path, payload, checksum, entry_count, used_at) VALUES (?, ?, ?, ?, ?, ?, ?)")
                        .bind(encoded_key)
                        .bind(&key.library)
                        .bind(&key.path)
                        .bind(payload)
                        .bind(checksum)
                        .bind(cost as i64)
                        .bind(now)
                        .execute(&mut *transaction)
                        .await?;
                    self.trim(&mut transaction).await?;
                    transaction.commit().await?;
                    Ok::<_, Error>(())
                }
                .instrument(span)
                .await?;
            }
            PendingWrite::Touch { .. } => {
                sqlx::query("UPDATE summaries SET used_at = ? WHERE cache_key = ?")
                    .bind(now)
                    .bind(encoded_key)
                    .execute(&self.pool)
                    .await?;
            }
        }
        Ok(())
    }

    async fn trim(&self, transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>) -> Result<()> {
        loop {
            let (entries, bytes): (i64, i64) = sqlx::query_as("SELECT COALESCE(SUM(entry_count), 0), COALESCE(SUM(length(payload)), 0) FROM summaries")
                .fetch_one(&mut **transaction)
                .await?;
            if entries <= self.config.snapshot_capacity_entries as i64 && bytes <= self.config.summary_index_capacity_bytes.min(i64::MAX as u64) as i64 {
                break;
            }
            sqlx::query("DELETE FROM summaries WHERE cache_key = (SELECT cache_key FROM summaries ORDER BY used_at, cache_key LIMIT 1)")
                .execute(&mut **transaction)
                .await?;
        }
        Ok(())
    }

    async fn encode(&self, job: &PendingWrite) -> Result<Option<Vec<u8>>> {
        match job {
            PendingWrite::Save { snapshot, .. } => {
                let snapshot = snapshot.clone();
                let limit = self.config.summary_index_capacity_bytes.min(MAX_PAYLOAD as u64) as usize;
                let encoded = self
                    .budget
                    .io()
                    .ticket(WorkClass::Background)
                    .acquire()
                    .await?
                    .run_blocking(move || {
                        let mut output = PayloadWriter {
                            bytes: Vec::with_capacity(limit.min(32768)),
                            limit,
                        };
                        serde_json::to_writer(&mut output, &*snapshot).ok().map(|()| output.bytes)
                    })
                    .await
                    .map_err(|error| error.with_message("cannot encode summary index"))?;
                Ok(encoded)
            }
            PendingWrite::Touch { .. } => Ok(Some(Vec::new())),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use jiff::SignedDuration;
    use testresult::TestResult;

    use omnius_core_base::clock::FakeClockUtc;

    use crate::{
        model::{EntrySummary, EntryType},
        service::{
            SnapshotVersion,
            listing::summary::{SummaryData, SummaryEntry, SummaryIndex, SummaryOptions},
        },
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
            SummaryPersistence::open(self.dir.path(), config, self.clock.clone(), self.epochs.clone(), Arc::new(WorkBudget::default())).await
        }

        async fn index(&self) -> Arc<SummaryIndex> {
            SummaryIndex::open(Default::default(), self.clock.clone(), self.dir.path(), Arc::new(WorkBudget::default())).await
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
        sqlx::query("UPDATE summaries SET checksum = 'bad'").execute(&persistence.state.pool).await?;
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
        sqlx::query("PRAGMA user_version = 999").execute(&other_format.state.pool).await?;
        other_format.state.pool.close().await;

        let replaced = fixture.open(Default::default()).await.unwrap();
        assert!(!fixture.is_stored(&replaced, "/").await, "another format");
        fixture.store(&replaced, "/").await;
        replaced.state.pool.close().await;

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
        persistence.state.pool.close().await;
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
        persistence.state.pool.close().await;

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
        assert!(data("/").valid_for(&key("/")));
        assert!(!data("/").valid_for(&key("/elsewhere")), "another folder");
        let cases: [(&str, fn(&mut SummaryData)); 3] = [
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
