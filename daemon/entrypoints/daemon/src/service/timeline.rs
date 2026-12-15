use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use jiff::Timestamp;
use omnius_core_base::clock::Clock;
use serde::Deserialize;

use omnius_pxna_engine::service::{ArchiveIdentity, SourceFingerprint};

use crate::{
    config::LibraryConfig,
    prelude::*,
    service::listing::{ListOptions, ListingSnapshot, NameIndex, SnapshotTimeline},
};

mod date;
mod index;
mod rules;
mod scanner;
mod scope;

pub use date::*;
pub use index::*;
pub use rules::*;
pub use scanner::*;
pub use scope::*;

/// 定期の集計の時機を確かめる間隔。
const SCHEDULE_TICK: Duration = Duration::from_secs(60);

/// タイムラインのタイムゾーン、集計の間隔と同時実行数。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TimelineConfig {
    /// 更新日時と `creation_time` を直す先の IANA の名前。省略時は `TZ` か OS の設定、どちらもなければ UTC にする。
    pub time_zone: Option<String>,
    /// 最後に全体の集計を終えてから次の集計までの秒数。0 なら定期の集計を持たない。
    pub scan_interval_secs: u64,
    pub max_concurrent_extractions: usize,
    pub max_concurrent_probes: usize,
    /// Rules that read a timeline date from the file name. They are tried in order.
    #[serde(default)]
    pub date_rules: Vec<DateRuleConfig>,
}

impl Default for TimelineConfig {
    fn default() -> Self {
        Self {
            time_zone: None,
            scan_interval_secs: 86_400,
            max_concurrent_extractions: 1,
            max_concurrent_probes: 1,
            date_rules: Vec::new(),
        }
    }
}

impl TimelineConfig {
    pub fn validate(&self, libraries: &[LibraryConfig]) -> Result<()> {
        if self.max_concurrent_extractions == 0 || self.max_concurrent_probes == 0 {
            return Err(Error::new(ErrorKind::InvalidFormat).with_message("[timeline] concurrency must be positive"));
        }
        TimelineZone::new(self.time_zone.as_deref()).map_err(|error| Error::from_error(error, ErrorKind::InvalidFormat).with_message("invalid [timeline] time_zone"))?;
        DateRules::new(&self.date_rules, libraries)?;
        Ok(())
    }
}

/// Library の集計の状態。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineStatus {
    pub library_id: String,
    pub running: bool,
    pub processed_files: u64,
    pub completed_at: Option<Timestamp>,
}

/// A running scan of a Library: the files it has processed, and its end, with the error message when it failed.
#[derive(Clone)]
pub struct ScanHandle {
    pub progress: Arc<AtomicU64>,
    pub finished: tokio::sync::watch::Receiver<Option<std::result::Result<(), String>>>,
}

/// Library ごとのタイムラインの索引を集計し、Library を横断したページと月ごとの件数、Library ごとの状態を返す。
pub struct TimelineService {
    libraries: Vec<LibraryConfig>,
    index: Arc<TimelineIndex>,
    names: Arc<NameIndex>,
    scanner: Arc<TimelineScanner>,
    interval: Option<Duration>,
    clock: Arc<dyn Clock + Send + Sync>,
    /// 全体の集計を実行中の Library と、その処理したファイルの数。
    running: Mutex<HashMap<String, ScanHandle>>,
}

impl TimelineService {
    pub async fn open(
        config: &TimelineConfig,
        libraries: &[LibraryConfig],
        resources: ScanResources,
        names: Arc<NameIndex>,
        dir: &Path,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Result<Arc<Self>> {
        let zone = TimelineZone::new(config.time_zone.as_deref())?;
        let rules = DateRules::new(&config.date_rules, libraries)?;
        let index = Arc::new(TimelineIndex::open(dir).await?);
        index.reset_for_date_rules(rules.fingerprint(), !config.date_rules.is_empty()).await?;
        index.rezone(&zone).await?;
        let scanner = Arc::new(TimelineScanner::new(
            resources,
            index.clone(),
            names.clone(),
            zone,
            rules,
            ScanLimits {
                extractions: config.max_concurrent_extractions,
                probes: config.max_concurrent_probes,
            },
        ));
        Ok(Arc::new(Self {
            libraries: libraries.to_vec(),
            index,
            names,
            scanner,
            interval: (config.scan_interval_secs > 0).then(|| Duration::from_secs(config.scan_interval_secs)),
            clock,
            running: Mutex::new(HashMap::new()),
        }))
    }

    /// 起動時の集計と、定期の集計を始める task を作る。
    ///
    /// 起動時は、索引にファイルの行を持たない Library と、名前の索引が使えない Library を集計する。以後は、最後に集計を終えてから間隔が過ぎた Library を集計する。
    pub fn start(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            if let Some(service) = weak.upgrade() {
                service
                    .start_where(|service, library| async move { Ok(!service.index.has_files(&library.id).await? || !service.names.is_usable_checked(&library.id).await) })
                    .await;
            }
            let mut ticks = tokio::time::interval(SCHEDULE_TICK);
            loop {
                ticks.tick().await;
                let Some(service) = weak.upgrade() else {
                    break;
                };
                service.start_where(|service, library| async move { service.is_due(&library).await }).await;
            }
        });
    }

    async fn start_where<F, Fut>(self: &Arc<Self>, condition: F)
    where
        F: Fn(Arc<Self>, LibraryConfig) -> Fut,
        Fut: Future<Output = Result<bool>>,
    {
        for library in self.libraries.clone() {
            match condition(self.clone(), library.clone()).await {
                Ok(true) => {
                    self.start_scan(&library);
                }
                Ok(false) => {}
                Err(error) => warn!(library = %library.id, ?error, "timeline: cannot check the scan schedule"),
            }
        }
    }

    async fn is_due(&self, library: &LibraryConfig) -> Result<bool> {
        let Some(interval) = self.interval else {
            return Ok(false);
        };
        Ok(match self.index.completed_at(&library.id).await? {
            None => true,
            Some(completed) => self.clock.now() - completed >= jiff::SignedDuration::try_from(interval).unwrap_or(jiff::SignedDuration::MAX),
        })
    }

    /// 全体の集計を始める。同じ Library の全体の集計が実行中なら、それを返す。
    fn start_scan(self: &Arc<Self>, library: &LibraryConfig) -> ScanHandle {
        let (handle, finished) = {
            let mut running = self.running.lock();
            if let Some(handle) = running.get(&library.id) {
                return handle.clone();
            }
            let (finished, receiver) = tokio::sync::watch::channel(None);
            let handle = ScanHandle {
                progress: Arc::new(AtomicU64::new(0)),
                finished: receiver,
            };
            running.insert(library.id.clone(), handle.clone());
            (handle, finished)
        };
        let service = self.clone();
        let library = library.clone();
        let progress = handle.progress.clone();
        tokio::spawn(async move {
            let result = service.full_scan(&library, &progress).await;
            if let Err(error) = &result {
                warn!(library = %library.id, ?error, "timeline: scan failed");
            }
            service.running.lock().remove(&library.id);
            finished.send_replace(Some(result.map_err(|error| error.to_string())));
        });
        handle
    }

    async fn full_scan(&self, library: &LibraryConfig, progress: &AtomicU64) -> Result<()> {
        let generation = self.index.begin_scan(&library.id).await?;
        self.names.begin_scan(&library.id, generation).await;
        info!(library = %library.id, generation, "timeline: scan started");
        let target = TimelineScan {
            library,
            scope: "/",
            generation,
            scoped: false,
            progress,
        };
        self.scanner.scan(&target).await?;
        self.index.complete_scan(&library.id, self.clock.now()).await?;
        self.names.mark_usable(&library.id, generation).await;
        info!(library = %library.id, files = progress.load(Ordering::Relaxed), "timeline: scan completed");
        Ok(())
    }

    /// 要求を受けて全体の集計を始め、実行中の集計を返す。実行中の集計があれば、それに加わる。
    pub fn scan(self: &Arc<Self>, library_id: &str) -> Result<ScanHandle> {
        let library = self.library(library_id)?.clone();
        Ok(self.start_scan(&library))
    }

    pub async fn status(&self, library_id: &str) -> Result<TimelineStatus> {
        let library = self.library(library_id)?;
        let progress = self.running.lock().get(&library.id).map(|handle| handle.progress.clone());
        Ok(TimelineStatus {
            library_id: library.id.clone(),
            running: progress.is_some(),
            processed_files: progress.map(|progress| progress.load(Ordering::Relaxed)).unwrap_or(0),
            completed_at: self.index.completed_at(&library.id).await?,
        })
    }

    #[cfg(test)]
    /// `library_ids` の Entry を 1 本の並びにしたページ。どれかの Library がなければ `NotFound` にする。
    pub async fn page(&self, library_ids: &[String], anchor: &TimelineAnchor, limit: usize) -> Result<TimelinePage> {
        self.libraries(library_ids)?;
        self.index.page(library_ids, anchor, limit).await
    }

    /// The rows of `reading` as a sequence to merge, which `ScopeTimeline` reads the index through. A location in a Library that does not exist is `NotFound`.
    pub fn rows(&self, reading: TimelineReading) -> Result<RowSequence> {
        let libraries = reading.libraries().map(str::to_string).collect::<Vec<_>>();
        self.libraries(&libraries)?;
        Ok(RowSequence::new(self.index.clone(), reading))
    }

    /// The order of the matches of `snapshot`, the snapshot of a location in `library_id`, by the timeline dates of their rows. A Library that does not exist is `NotFound`.
    pub async fn snapshot_timeline(&self, snapshot: &Arc<ListingSnapshot>, library_id: &str, options: &ListOptions) -> Result<SnapshotTimeline> {
        self.library(library_id)?;
        snapshot.timeline(library_id, options, &self.index).await
    }

    #[cfg(test)]
    /// `library_ids` の月ごとの件数の和。どれかの Library がなければ `NotFound` にする。
    pub async fn months(&self, library_ids: &[String]) -> Result<Vec<(String, u64)>> {
        self.libraries(library_ids)?;
        self.index.months(library_ids).await
    }

    /// `library_ids` の Library をすべて返す。1 つでもなければ `NotFound` にする。
    pub fn libraries(&self, library_ids: &[String]) -> Result<Vec<&LibraryConfig>> {
        library_ids.iter().map(|library_id| self.library(library_id)).collect()
    }

    pub fn library(&self, library_id: &str) -> Result<&LibraryConfig> {
        self.libraries
            .iter()
            .find(|library| library.id == library_id)
            .ok_or_else(|| Error::new(ErrorKind::NotFound).with_message("library not found"))
    }

    // ---- daemon 自身の変更 ----

    /// 変更した Entry の Library 相対パスを受け取る。もう存在しない path の行を消し、存在する path の範囲の集計を背景で始める。
    ///
    /// 行を消し終えてから戻るので、呼び出し側が応答を返した時点で、消えた Entry はページに現れない。
    pub async fn changed(self: &Arc<Self>, changes: &HashMap<String, Vec<String>>) {
        for (library_id, paths) in changes {
            let Ok(library) = self.library(library_id).cloned() else {
                continue;
            };
            // 消えた path と、上書きされたファイルの行は、応答の前に消す。親フォルダの陰になる子も、1 つずつ調べる。
            let mut existing = Vec::new();
            let mut stale = Vec::new();
            let mut gone = Vec::new();
            let mut sorted = paths.clone();
            sorted.sort();
            sorted.dedup();
            for path in sorted {
                let present = tokio::fs::symlink_metadata(Self::local(&library, &path)).await.is_ok();
                // 上書きされて中身が変わったファイルの行は消す。新しい中身の行は、範囲の集計が足す。
                if !present || self.scanner.is_replaced(&library, &path).await.unwrap_or(false) {
                    stale.push(path.clone());
                }
                if present {
                    existing.push(path);
                } else {
                    gone.push(path);
                }
            }
            if !stale.is_empty() {
                let lock = self.scanner.lock(&library.id);
                let _guard = lock.lock().await;
                for path in &stale {
                    if let Err(error) = self.index.remove(&library.id, path).await {
                        warn!(library = %library.id, path, ?error, "timeline: cannot remove changed entries");
                    }
                }
                // The name index holds every Entry, not only the images and videos, so only what has gone leaves it here.
                for path in &gone {
                    self.names.remove(&library.id, path).await;
                }
            }
            self.reconcile(&library.id, &existing);
        }
    }

    /// Removes the rows of the Entry at `path` and everything under it, from the timeline and the name index, as a deletion arrives.
    /// It does not check whether the path exists, so a later Entry at the same path is never taken for the deleted one.
    pub async fn removed(&self, library_id: &str, path: &str) -> Result<()> {
        let library = self.library(library_id)?;
        let lock = self.scanner.lock(&library.id);
        let _guard = lock.lock().await;
        self.index.remove(&library.id, path).await?;
        self.names.remove(&library.id, path).await;
        Ok(())
    }

    /// Removes the timeline rows of the contents a published file replaced. The name stays in the name index, and range aggregation adds the new contents.
    pub async fn replaced(&self, library_id: &str, path: &str) -> Result<()> {
        let library = self.library(library_id)?;
        let lock = self.scanner.lock(&library.id);
        let _guard = lock.lock().await;
        self.index.remove(&library.id, path).await
    }

    /// Starts range aggregation in the background for paths that exist after a change. A path under another one is covered by the outer one.
    pub fn reconcile(self: &Arc<Self>, library_id: &str, paths: &[String]) {
        let Ok(library) = self.library(library_id).cloned() else {
            return;
        };
        let paths = Self::outermost(paths);
        if paths.is_empty() {
            return;
        }
        let service = self.clone();
        tokio::spawn(async move {
            for path in paths {
                if let Err(error) = service.scoped_scan(&library, &path).await {
                    warn!(library = %library.id, path, ?error, "timeline: cannot scan changed entries");
                }
            }
        });
    }

    /// 同じ Library の中の名前の変更と移動を、行の付け替えで反映する。並びの日時は読み直さない。
    pub async fn renamed(&self, library_id: &str, src: &str, dst: &str) -> Result<()> {
        let library = self.library(library_id)?;
        let lock = self.scanner.lock(&library.id);
        let _guard = lock.lock().await;
        self.names.rename(&library.id, src, dst).await;
        for archive in self.index.rename(&library.id, src, dst).await? {
            let local = Self::local(library, &archive);
            let Ok(fingerprint) = SourceFingerprint::read(&local).await else {
                // The record of the name index is of the identity at the old path, so it is dropped and the archive is read again.
                self.names.forget_archive(&library.id, &archive).await;
                continue;
            };
            let identity = ArchiveIdentity::from_local(&local.to_string_lossy(), &fingerprint).to_hex();
            self.index.set_archive_identity(&library.id, &archive, &identity).await?;
            self.names.set_archive_identity(&library.id, &archive, &identity).await;
        }
        Ok(())
    }

    async fn scoped_scan(&self, library: &LibraryConfig, path: &str) -> Result<()> {
        let progress = AtomicU64::new(0);
        let target = TimelineScan {
            library,
            scope: path,
            generation: self.index.generation(&library.id).await?,
            scoped: true,
            progress: &progress,
        };
        self.scanner.scan(&target).await
    }

    /// ほかの path の配下にある path を除く。
    fn outermost(paths: &[String]) -> Vec<String> {
        let mut sorted = paths.to_vec();
        sorted.sort();
        sorted.dedup();
        let mut result: Vec<String> = Vec::new();
        for path in sorted {
            if result.iter().any(|parent| parent == "/" || path.starts_with(&format!("{parent}/"))) {
                continue;
            }
            result.push(path);
        }
        result
    }

    fn local(library: &LibraryConfig, relative: &str) -> PathBuf {
        let mut path = library.path.clone();
        for segment in relative.split('/').filter(|segment| !segment.is_empty()) {
            path.push(segment);
        }
        path
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::Cursor,
        path::{Path, PathBuf},
        time::{Duration as StdDuration, SystemTime},
    };

    use omnius_core_base::{clock::ClockUtc, tsid::TsidProviderImpl};
    use omnius_pxna_engine::service::{ArchiveRuntime, LocalStorageDriver, MediaOptions, MediaTools, StorageService, WorkBudget};
    use rand::{SeedableRng as _, rngs::ChaCha20Rng};
    use sevenz_rust2::{ArchiveEntry as SevenZipEntry, ArchiveWriter, SourceReader};
    use testresult::TestResult;

    use super::*;

    const LIBRARY: &str = "lib";
    const NESTED: &str = "sub";

    struct Fixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
        state: PathBuf,
        /// Where the name index file lives, as under the listing state directory in the daemon.
        names: PathBuf,
    }

    impl Fixture {
        fn new() -> TestResult<Self> {
            let dir = tempfile::tempdir()?;
            let root = dir.path().join("library");
            let state = dir.path().join("state");
            let names = dir.path().join("listing");
            std::fs::create_dir_all(&root)?;
            Ok(Self { _dir: dir, root, state, names })
        }

        fn library(&self) -> LibraryConfig {
            LibraryConfig {
                id: LIBRARY.to_string(),
                name: "Lib".to_string(),
                path: self.root.clone(),
                readonly: false,
            }
        }

        async fn service(&self, zone: &str, interval_secs: u64) -> TestResult<Arc<TimelineService>> {
            self.service_with_rules(zone, interval_secs, Vec::new()).await
        }

        /// The name index of this Fixture's Library. Every call opens the same file again.
        async fn names(&self) -> Arc<NameIndex> {
            let names = Arc::new(NameIndex::open(&self.names).await);
            names.verified().await;
            names
        }

        async fn service_with_rules(&self, zone: &str, interval_secs: u64, date_rules: Vec<DateRuleConfig>) -> TestResult<Arc<TimelineService>> {
            self.service_with_names(zone, interval_secs, date_rules, self.names().await).await
        }

        /// A Library rooted at the folder `sub` of the first one, so one file is seen by both.
        fn nested_library(&self) -> LibraryConfig {
            LibraryConfig {
                id: NESTED.to_string(),
                name: "Sub".to_string(),
                path: self.root.join("sub"),
                readonly: false,
            }
        }

        async fn service_with_names(&self, zone: &str, interval_secs: u64, date_rules: Vec<DateRuleConfig>, names: Arc<NameIndex>) -> TestResult<Arc<TimelineService>> {
            self.service_with_libraries(zone, interval_secs, date_rules, names, &[self.library()]).await
        }

        async fn service_with_libraries(
            &self,
            zone: &str,
            interval_secs: u64,
            date_rules: Vec<DateRuleConfig>,
            names: Arc<NameIndex>,
            libraries: &[LibraryConfig],
        ) -> TestResult<Arc<TimelineService>> {
            let rng = ChaCha20Rng::try_from_rng(&mut rand::rngs::SysRng)?;
            let tsid = Arc::new(Mutex::new(TsidProviderImpl::new(omnius_core_base::clock::ClockUtc, rng, 16)));
            let budget = Arc::new(WorkBudget::default());
            let storage = Arc::new(StorageService::new(
                Arc::new(LocalStorageDriver::new(tsid, budget.clone())),
                Arc::new(ArchiveRuntime::new(Default::default(), budget.clone())?),
            ));
            let config = TimelineConfig {
                time_zone: Some(zone.to_string()),
                scan_interval_secs: interval_secs,
                date_rules,
                ..TimelineConfig::default()
            };
            Ok(TimelineService::open(
                &config,
                libraries,
                ScanResources {
                    storage,
                    tools: MediaTools::new(MediaOptions::default(), StdDuration::from_secs(10)),
                    budget,
                },
                names,
                &self.state,
                Arc::new(ClockUtc),
            )
            .await?)
        }

        fn path(&self, relative: &str) -> PathBuf {
            self.root.join(relative)
        }

        /// Simulate an index written before date rules existed.
        async fn forget_date_rules(&self) -> TestResult {
            let options = sqlx::sqlite::SqliteConnectOptions::new().filename(self.state.join("index.db"));
            let pool = sqlx::SqlitePool::connect_with(options).await?;
            sqlx::query("DELETE FROM timeline_settings WHERE key = 'date_rules'").execute(&pool).await?;
            pool.close().await;
            Ok(())
        }
    }

    /// Exif の撮影日時だけを持つ JPEG。
    fn exif_jpeg(taken: &str) -> Vec<u8> {
        let mut jpeg = Vec::new();
        image::RgbImage::new(8, 8).write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg).unwrap();
        let mut date = taken.as_bytes().to_vec();
        date.push(0);
        let mut tiff = vec![0x49, 0x49, 0x2a, 0x00, 8, 0, 0, 0];
        // IFD0: Exif IFD への pointer が 1 つ。Exif IFD は 26 byte 目から始まる。
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x8769u16.to_le_bytes());
        tiff.extend_from_slice(&4u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&26u32.to_le_bytes());
        tiff.extend_from_slice(&[0; 4]);
        // Exif IFD: DateTimeOriginal が 1 つ。値は IFD の直後（44 byte 目）に置く。
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x9003u16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&(date.len() as u32).to_le_bytes());
        tiff.extend_from_slice(&44u32.to_le_bytes());
        tiff.extend_from_slice(&[0; 4]);
        tiff.extend_from_slice(&date);

        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        let mut output = jpeg[..2].to_vec();
        output.extend_from_slice(&[0xff, 0xe1]);
        output.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
        output.extend_from_slice(&app1);
        output.extend_from_slice(&jpeg[2..]);
        output
    }

    fn plain_png() -> Vec<u8> {
        let mut png = Vec::new();
        image::RgbaImage::new(4, 4).write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        png
    }

    fn write_7z(path: &Path, entries: &[(&str, Vec<u8>)]) -> TestResult {
        let mut writer = ArchiveWriter::create(path)?;
        writer.push_archive_entries(
            entries.iter().map(|(name, _)| SevenZipEntry::new_file(name)).collect(),
            entries.iter().map(|(_, bytes)| SourceReader::new(Cursor::new(bytes.clone()))).collect(),
        )?;
        writer.finish()?;
        Ok(())
    }

    /// 更新時刻を UNIX 時刻の秒で設定する。
    fn set_modified(path: &Path, secs: u64) -> TestResult {
        let file = std::fs::OpenOptions::new().write(true).open(path)?;
        file.set_modified(SystemTime::UNIX_EPOCH + StdDuration::from_secs(secs))?;
        Ok(())
    }

    /// 2024-01-02T03:04:05Z。
    const T_2024_01_02: u64 = 1_704_164_645;
    /// 2025-01-02T03:04:05Z。
    const T_2025_01_02: u64 = 1_735_787_045;
    /// 2023-07-07T00:00:00Z。
    const T_2023_07_07: u64 = 1_688_688_000;

    async fn wait_scan(service: &Arc<TimelineService>) -> TestResult {
        service.scan(LIBRARY)?;
        wait_idle(service, LIBRARY).await
    }

    /// Waits by elapsed time, not by a count of polls: a Windows runner scans archives an order of magnitude slower than
    /// Linux and macOS, and rounds each short sleep up to its timer resolution.
    async fn wait_idle(service: &Arc<TimelineService>, library: &str) -> TestResult {
        let deadline = tokio::time::Instant::now() + StdDuration::from_secs(120);
        loop {
            let status = service.status(library).await?;
            if !status.running && status.completed_at.is_some() {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("scan did not finish".into());
            }
            tokio::time::sleep(StdDuration::from_millis(50)).await;
        }
    }

    async fn wait_until<F, Fut>(mut condition: F) -> TestResult
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = TestResult<bool>>,
    {
        for _ in 0..200 {
            if condition().await? {
                return Ok(());
            }
            tokio::time::sleep(StdDuration::from_millis(50)).await;
        }
        Err("condition was not met".into())
    }

    async fn listed(service: &Arc<TimelineService>) -> TestResult<Vec<(String, String, TimelineDateSource)>> {
        let page = service.page(&[LIBRARY.to_string()], &TimelineAnchor::Newest, 100).await?;
        Ok(page
            .rows
            .iter()
            .map(|listed| (listed.row.path.clone(), listed.row.date.text(), listed.row.date.source))
            .collect())
    }

    async fn paths(service: &Arc<TimelineService>) -> TestResult<Vec<String>> {
        Ok(listed(service).await?.into_iter().map(|(path, _, _)| path).collect())
    }

    fn changes(paths: &[&str]) -> HashMap<String, Vec<String>> {
        HashMap::from([(LIBRARY.to_string(), paths.iter().map(|path| path.to_string()).collect())])
    }

    #[tokio::test]
    async fn scan_orders_entries_by_date_and_counts_months_test() -> TestResult {
        let fixture = Fixture::new()?;
        std::fs::write(fixture.path("a.jpg"), exif_jpeg("2024:05:01 12:34:56"))?;
        std::fs::write(fixture.path("b.png"), plain_png())?;
        set_modified(&fixture.path("b.png"), T_2025_01_02)?;
        write_7z(&fixture.path("c.7z"), &[("x.jpg", exif_jpeg("2024:06:01 00:00:00")), ("y.png", plain_png())])?;
        set_modified(&fixture.path("c.7z"), T_2023_07_07)?;
        std::fs::create_dir(fixture.path(".hidden"))?;
        std::fs::write(fixture.path(".hidden/h.jpg"), plain_png())?;
        std::fs::write(fixture.path("notes.txt"), b"text")?;

        let service = fixture.service("UTC", 0).await?;
        wait_scan(&service).await?;

        assert_eq!(
            listed(&service).await?,
            [
                ("/b.png".to_string(), "2025-01-02T03:04:05".to_string(), TimelineDateSource::Modified),
                ("/c.7z/x.jpg".to_string(), "2024-06-01T00:00:00".to_string(), TimelineDateSource::Exif),
                ("/a.jpg".to_string(), "2024-05-01T12:34:56".to_string(), TimelineDateSource::Exif),
                ("/c.7z/y.png".to_string(), "2023-07-07T00:00:00".to_string(), TimelineDateSource::ArchiveModified),
            ]
        );
        let months = service.months(&[LIBRARY.to_string()]).await?;
        assert_eq!(
            months,
            [
                ("2025-01".to_string(), 1),
                ("2024-06".to_string(), 1),
                ("2024-05".to_string(), 1),
                ("2023-07".to_string(), 1)
            ]
        );
        let total = service.page(&[LIBRARY.to_string()], &TimelineAnchor::Newest, 100).await?.rows.len() as u64;
        assert_eq!(months.iter().map(|(_, count)| count).sum::<u64>(), total);
        Ok(())
    }

    #[tokio::test]
    async fn date_rules_read_names_before_exif_and_archives_test() -> TestResult {
        let fixture = Fixture::new()?;
        std::fs::write(fixture.path("IMG-20240102_030405.jpg"), exif_jpeg("2024:05:01 12:34:56"))?;
        write_7z(
            &fixture.path("c.7z"),
            &[("IMG-20200304_050607.jpg", exif_jpeg("2024:06:01 00:00:00")), ("x.jpg", exif_jpeg("2024:07:01 00:00:00"))],
        )?;
        let service = fixture
            .service_with_rules(
                "UTC",
                0,
                vec![DateRuleConfig {
                    library: None,
                    path: "**/IMG-*".to_string(),
                    name: r"IMG-(?P<date>\d{8}_\d{6})".to_string(),
                    format: "%Y%m%d_%H%M%S".to_string(),
                    time_zone: None,
                }],
            )
            .await?;
        wait_scan(&service).await?;

        assert_eq!(
            listed(&service).await?,
            [
                ("/c.7z/x.jpg".to_string(), "2024-07-01T00:00:00".to_string(), TimelineDateSource::Exif),
                ("/IMG-20240102_030405.jpg".to_string(), "2024-01-02T03:04:05".to_string(), TimelineDateSource::FileName),
                ("/c.7z/IMG-20200304_050607.jpg".to_string(), "2020-03-04T05:06:07".to_string(), TimelineDateSource::FileName),
            ]
        );
        Ok(())
    }

    #[tokio::test]
    async fn date_rule_time_zone_is_shifted_into_the_timeline_zone_test() -> TestResult {
        let fixture = Fixture::new()?;
        std::fs::write(fixture.path("IMG-20240501120000.png"), plain_png())?;
        let service = fixture
            .service_with_rules(
                "UTC",
                0,
                vec![DateRuleConfig {
                    library: None,
                    path: "**".to_string(),
                    name: r"IMG-(?P<date>\d{14})".to_string(),
                    format: "%Y%m%d%H%M%S".to_string(),
                    time_zone: Some("Asia/Tokyo".to_string()),
                }],
            )
            .await?;
        wait_scan(&service).await?;

        assert_eq!(
            listed(&service).await?,
            [("/IMG-20240501120000.png".to_string(), "2024-05-01T03:00:00".to_string(), TimelineDateSource::FileName)]
        );
        Ok(())
    }

    #[tokio::test]
    async fn changing_date_rules_rereads_dates_test() -> TestResult {
        let fixture = Fixture::new()?;
        std::fs::write(fixture.path("IMG-20240102_030405.jpg"), exif_jpeg("2024:05:01 12:34:56"))?;
        let rule = DateRuleConfig {
            library: None,
            path: "**".to_string(),
            name: r"IMG-(?P<date>\d{8}_\d{6})".to_string(),
            format: "%Y%m%d_%H%M%S".to_string(),
            time_zone: None,
        };
        let service = fixture.service_with_rules("UTC", 0, vec![rule]).await?;
        wait_scan(&service).await?;
        assert_eq!(listed(&service).await?[0].2, TimelineDateSource::FileName);

        let service = fixture.service_with_rules("UTC", 0, Vec::new()).await?;
        wait_scan(&service).await?;
        assert_eq!(
            listed(&service).await?,
            [("/IMG-20240102_030405.jpg".to_string(), "2024-05-01T12:34:56".to_string(), TimelineDateSource::Exif)],
            "a rule change rereads even when the file version is the same"
        );
        Ok(())
    }

    #[tokio::test]
    async fn configuring_date_rules_for_an_old_index_rereads_dates_test() -> TestResult {
        let fixture = Fixture::new()?;
        std::fs::write(fixture.path("IMG-20240102_030405.jpg"), exif_jpeg("2024:05:01 12:34:56"))?;

        let service = fixture.service("UTC", 0).await?;
        wait_scan(&service).await?;
        assert_eq!(listed(&service).await?[0].2, TimelineDateSource::Exif);

        fixture.forget_date_rules().await?;
        let service = fixture
            .service_with_rules(
                "UTC",
                0,
                vec![DateRuleConfig {
                    library: None,
                    path: "**".to_string(),
                    name: r"IMG-(?P<date>\d{8}_\d{6})".to_string(),
                    format: "%Y%m%d_%H%M%S".to_string(),
                    time_zone: None,
                }],
            )
            .await?;
        wait_scan(&service).await?;
        assert_eq!(
            listed(&service).await?,
            [("/IMG-20240102_030405.jpg".to_string(), "2024-01-02T03:04:05".to_string(), TimelineDateSource::FileName)],
            "an old index without a recorded rule list is reread once rules are configured"
        );
        Ok(())
    }

    #[tokio::test]
    async fn unchanged_files_are_not_read_again_test() -> TestResult {
        let fixture = Fixture::new()?;
        let path = fixture.path("a.jpg");
        std::fs::write(&path, exif_jpeg("2024:05:01 12:34:56"))?;
        set_modified(&path, T_2024_01_02)?;
        let service = fixture.service("UTC", 0).await?;
        wait_scan(&service).await?;
        assert_eq!(listed(&service).await?[0].1, "2024-05-01T12:34:56");

        // 同じ大きさと更新時刻のまま中身を変える。読み直さなければ、古い日時が残る。
        std::fs::write(&path, exif_jpeg("2020:01:01 00:00:00"))?;
        set_modified(&path, T_2024_01_02)?;
        wait_scan(&service).await?;
        assert_eq!(listed(&service).await?[0].1, "2024-05-01T12:34:56", "変わっていないファイルは読み直さない");

        set_modified(&path, T_2025_01_02)?;
        wait_scan(&service).await?;
        assert_eq!(listed(&service).await?[0].1, "2020-01-01T00:00:00", "更新時刻が変われば読み直す");
        Ok(())
    }

    #[tokio::test]
    async fn removing_an_image_from_an_archive_drops_its_entry_test() -> TestResult {
        let fixture = Fixture::new()?;
        let archive = fixture.path("c.7z");
        write_7z(&archive, &[("a.jpg", exif_jpeg("2024:01:01 00:00:00")), ("b.jpg", exif_jpeg("2024:02:01 00:00:00"))])?;
        let service = fixture.service("UTC", 0).await?;
        wait_scan(&service).await?;
        assert_eq!(paths(&service).await?, ["/c.7z/b.jpg", "/c.7z/a.jpg"]);

        write_7z(&archive, &[("a.jpg", exif_jpeg("2024:01:01 00:00:00"))])?;
        wait_scan(&service).await?;
        assert_eq!(paths(&service).await?, ["/c.7z/a.jpg"]);
        assert_eq!(service.months(&[LIBRARY.to_string()]).await?, [("2024-01".to_string(), 1)]);
        Ok(())
    }

    #[tokio::test]
    async fn a_large_archive_is_published_in_parts_and_removed_with_its_file_test() -> TestResult {
        let fixture = Fixture::new()?;
        let names = (0..450).map(|i| format!("p{i:03}.jpg")).collect::<Vec<_>>();
        let entries = names.iter().map(|name| (name.as_str(), exif_jpeg("2024:03:03 03:03:03"))).collect::<Vec<_>>();
        write_7z(&fixture.path("big.7z"), &entries)?;
        let service = fixture.service("UTC", 0).await?;
        wait_scan(&service).await?;
        assert_eq!(service.months(&[LIBRARY.to_string()]).await?, [("2024-03".to_string(), 450)]);
        let page = service.page(&[LIBRARY.to_string()], &TimelineAnchor::Newest, 1000).await?;
        assert_eq!(page.rows.len(), 450);

        std::fs::remove_file(fixture.path("big.7z"))?;
        wait_scan(&service).await?;
        assert!(paths(&service).await?.is_empty());
        assert!(service.months(&[LIBRARY.to_string()]).await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn nested_archives_are_read_test() -> TestResult {
        let fixture = Fixture::new()?;
        let inner = fixture.path("inner.7z");
        write_7z(&inner, &[("deep.jpg", exif_jpeg("2022:02:02 02:02:02"))])?;
        let inner_bytes = std::fs::read(&inner)?;
        std::fs::remove_file(&inner)?;
        write_7z(&fixture.path("outer.7z"), &[("inner.7z", inner_bytes)])?;
        let service = fixture.service("UTC", 0).await?;
        wait_scan(&service).await?;
        assert_eq!(
            listed(&service).await?,
            [("/outer.7z/inner.7z/deep.jpg".to_string(), "2022-02-02T02:02:02".to_string(), TimelineDateSource::Exif)]
        );
        Ok(())
    }

    #[tokio::test]
    async fn changing_the_time_zone_rewrites_dates_without_reading_files_test() -> TestResult {
        let fixture = Fixture::new()?;
        let path = fixture.path("a.png");
        std::fs::write(&path, plain_png())?;
        set_modified(&path, T_2024_01_02)?;
        {
            let service = fixture.service("UTC", 0).await?;
            wait_scan(&service).await?;
            assert_eq!(listed(&service).await?[0].1, "2024-01-02T03:04:05");
        }
        let service = fixture.service("Asia/Tokyo", 0).await?;
        assert_eq!(listed(&service).await?[0].1, "2024-01-02T12:04:05", "UTC の更新日時を 9 時間進める");
        assert_eq!(service.months(&[LIBRARY.to_string()]).await?, [("2024-01".to_string(), 1)]);
        Ok(())
    }

    #[tokio::test]
    async fn deleted_entries_disappear_before_the_response_test() -> TestResult {
        let fixture = Fixture::new()?;
        std::fs::write(fixture.path("a.png"), plain_png())?;
        std::fs::write(fixture.path("b.png"), plain_png())?;
        set_modified(&fixture.path("a.png"), T_2024_01_02)?;
        set_modified(&fixture.path("b.png"), T_2025_01_02)?;
        let service = fixture.service("UTC", 0).await?;
        wait_scan(&service).await?;

        std::fs::remove_file(fixture.path("b.png"))?;
        service.changed(&changes(&["/b.png"])).await;
        assert_eq!(paths(&service).await?, ["/a.png"]);
        assert_eq!(service.months(&[LIBRARY.to_string()]).await?, [("2024-01".to_string(), 1)]);
        Ok(())
    }

    #[tokio::test]
    async fn overwritten_files_lose_their_old_entries_before_the_response_test() -> TestResult {
        let fixture = Fixture::new()?;
        write_7z(&fixture.path("c.7z"), &[("old.jpg", exif_jpeg("2024:01:01 00:00:00"))])?;
        std::fs::write(fixture.path("p.png"), plain_png())?;
        set_modified(&fixture.path("p.png"), T_2024_01_02)?;
        let service = fixture.service("UTC", 0).await?;
        wait_scan(&service).await?;
        assert_eq!(paths(&service).await?.len(), 2);

        write_7z(&fixture.path("c.7z"), &[("new.jpg", exif_jpeg("2025:01:01 00:00:00"))])?;
        std::fs::write(fixture.path("p.png"), [plain_png(), vec![0]].concat())?;
        service.changed(&changes(&["/c.7z", "/p.png"])).await;
        let right_away = paths(&service).await?;
        assert!(!right_away.contains(&"/c.7z/old.jpg".to_string()), "上書きされた archive の旧 Entry は応答の前に消える");
        assert!(!right_away.contains(&"/p.png".to_string()), "上書きされた画像の旧い行も消える");
        wait_until(|| async { Ok(paths(&service).await? == ["/c.7z/new.jpg", "/p.png"] || paths(&service).await? == ["/p.png", "/c.7z/new.jpg"]) }).await?;
        assert_eq!(service.months(&[LIBRARY.to_string()]).await?.iter().map(|(_, count)| count).sum::<u64>(), 2);
        Ok(())
    }

    #[tokio::test]
    async fn renamed_entries_keep_their_dates_and_are_reevaluated_test() -> TestResult {
        let fixture = Fixture::new()?;
        std::fs::create_dir(fixture.path("dir"))?;
        std::fs::write(fixture.path("dir/photo.png"), plain_png())?;
        std::fs::write(fixture.path("keep.png"), plain_png())?;
        set_modified(&fixture.path("dir/photo.png"), T_2024_01_02)?;
        set_modified(&fixture.path("keep.png"), T_2025_01_02)?;
        let service = fixture.service("UTC", 0).await?;
        wait_scan(&service).await?;

        // 同じ種類の名前への変更は、日時を保ったまま新しい path で返る。
        std::fs::rename(fixture.path("dir/photo.png"), fixture.path("dir/renamed.png"))?;
        service.renamed(LIBRARY, "/dir/photo.png", "/dir/renamed.png").await?;
        service.changed(&changes(&["/dir/photo.png", "/dir/renamed.png"])).await;
        assert_eq!(
            listed(&service).await?[1],
            ("/dir/renamed.png".to_string(), "2024-01-02T03:04:05".to_string(), TimelineDateSource::Modified)
        );

        // 対象外の拡張子、隠し項目、隠しフォルダの中へ変えると、範囲の集計の後に消える。
        for (to, relative) in [("dir/renamed.txt", "/dir/renamed.txt"), ("dir/.renamed.png", "/dir/.renamed.png")] {
            std::fs::rename(fixture.path("dir/renamed.png"), fixture.path(to))?;
            service.renamed(LIBRARY, "/dir/renamed.png", relative).await?;
            service.changed(&changes(&["/dir/renamed.png", relative])).await;
            wait_until(|| async { Ok(paths(&service).await? == ["/keep.png"]) }).await?;
            assert_eq!(service.months(&[LIBRARY.to_string()]).await?, [("2025-01".to_string(), 1)]);
            std::fs::rename(fixture.path(to), fixture.path("dir/renamed.png"))?;
            service.renamed(LIBRARY, relative, "/dir/renamed.png").await?;
            service.changed(&changes(&[relative, "/dir/renamed.png"])).await;
            wait_until(|| async { Ok(paths(&service).await?.len() == 2) }).await?;
        }

        std::fs::create_dir(fixture.path(".secret"))?;
        std::fs::rename(fixture.path("dir"), fixture.path(".secret/dir"))?;
        service.renamed(LIBRARY, "/dir", "/.secret/dir").await?;
        service.changed(&changes(&["/dir", "/.secret/dir"])).await;
        wait_until(|| async { Ok(paths(&service).await? == ["/keep.png"]) }).await?;
        assert_eq!(service.months(&[LIBRARY.to_string()]).await?, [("2025-01".to_string(), 1)]);
        Ok(())
    }

    #[tokio::test]
    async fn overwriting_an_archive_replaces_its_entries_test() -> TestResult {
        let fixture = Fixture::new()?;
        write_7z(&fixture.path("src.7z"), &[("a.jpg", exif_jpeg("2024:01:01 00:00:00"))])?;
        write_7z(&fixture.path("dst.7z"), &[("b.jpg", exif_jpeg("2024:02:01 00:00:00"))])?;
        let service = fixture.service("UTC", 0).await?;
        wait_scan(&service).await?;
        assert_eq!(paths(&service).await?.len(), 2);

        std::fs::rename(fixture.path("src.7z"), fixture.path("dst.7z"))?;
        service.renamed(LIBRARY, "/src.7z", "/dst.7z").await?;
        assert_eq!(paths(&service).await?, ["/dst.7z/a.jpg"], "置き換えられた宛先の Entry は応答の前に消える");
        assert_eq!(service.months(&[LIBRARY.to_string()]).await?, [("2024-01".to_string(), 1)]);

        // 付け替えた archive の identity は新しい path から決まるので、範囲の集計は読み直さずに世代だけを記録する。
        service.changed(&changes(&["/src.7z", "/dst.7z"])).await;
        tokio::time::sleep(StdDuration::from_millis(500)).await;
        assert_eq!(paths(&service).await?, ["/dst.7z/a.jpg"]);
        Ok(())
    }

    #[tokio::test]
    async fn a_scan_does_not_write_results_read_before_a_deletion_test() -> TestResult {
        let fixture = Fixture::new()?;
        std::fs::write(fixture.path("keep.png"), plain_png())?;
        let service = fixture.service("UTC", 0).await?;
        wait_scan(&service).await?;

        std::fs::write(fixture.path("new.png"), plain_png())?;
        // 変更の反映を模して排他を持つ間に、集計に新しいファイルを読ませ、その後で消す。
        let lock = service.scanner.lock(LIBRARY);
        let guard = lock.lock().await;
        service.scan(LIBRARY)?;
        tokio::time::sleep(StdDuration::from_millis(500)).await;
        std::fs::remove_file(fixture.path("new.png"))?;
        drop(guard);
        wait_until(|| async { Ok(!service.status(LIBRARY).await?.running) }).await?;
        assert_eq!(paths(&service).await?, ["/keep.png"], "消したファイルの行は書き込まれない");
        Ok(())
    }

    #[tokio::test]
    async fn startup_scans_only_empty_libraries_when_the_interval_is_zero_test() -> TestResult {
        let fixture = Fixture::new()?;
        std::fs::write(fixture.path("a.png"), plain_png())?;
        let service = fixture.service("UTC", 0).await?;
        service.start();
        wait_idle(&service, LIBRARY).await?;
        assert_eq!(paths(&service).await?, ["/a.png"], "索引が空の Library は間隔が 0 でも集計する");
        drop(service);

        std::fs::write(fixture.path("b.png"), plain_png())?;
        let service = fixture.service("UTC", 0).await?;
        service.start();
        tokio::time::sleep(StdDuration::from_millis(500)).await;
        assert!(!service.status(LIBRARY).await?.running);
        assert_eq!(paths(&service).await?, ["/a.png"], "ファイルの行がある Library は間隔が 0 なら集計しない");
        Ok(())
    }

    /// A Library with folders, non-media files, an archive, and hidden Entries.
    fn name_index_library(fixture: &Fixture) -> TestResult {
        std::fs::create_dir_all(fixture.path("sub/inner"))?;
        std::fs::create_dir_all(fixture.path(".hidden"))?;
        std::fs::write(fixture.path("a.png"), plain_png())?;
        std::fs::write(fixture.path("notes.txt"), b"notes")?;
        std::fs::write(fixture.path("sub/clip.mp4"), b"not really a video")?;
        std::fs::write(fixture.path("sub/inner/Readme.MD"), b"readme")?;
        std::fs::write(fixture.path(".secret.txt"), b"secret")?;
        std::fs::write(fixture.path(".hidden/x.png"), plain_png())?;
        write_7z(&fixture.path("pack.7z"), &[("inside.jpg", exif_jpeg("2024:01:01 00:00:00"))])?;
        Ok(())
    }

    /// The names `held` returns, in its order: sorted as `path:kind` strings.
    fn sorted(mut entries: Vec<&str>) -> Vec<String> {
        entries.sort();
        entries.into_iter().map(str::to_string).collect()
    }

    fn expected_names() -> Vec<String> {
        sorted(vec![
            "/a.png:3",
            "/notes.txt:1",
            "/pack.7z:2",
            "/pack.7z/inside.jpg:3",
            "/sub:0",
            "/sub/clip.mp4:4",
            "/sub/inner:0",
            "/sub/inner/Readme.MD:1",
        ])
    }

    #[tokio::test]
    async fn a_full_scan_holds_every_visible_entry_and_marks_the_index_usable_test() -> TestResult {
        let fixture = Fixture::new()?;
        name_index_library(&fixture)?;
        let names = fixture.names().await;
        let service = fixture.service_with_names("UTC", 0, Vec::new(), names.clone()).await?;
        assert!(!names.is_usable(LIBRARY).await);
        wait_scan(&service).await?;
        assert_eq!(
            names.held(LIBRARY).await,
            expected_names(),
            "non-media files, folders, and what is inside the archive are held; hidden Entries are not"
        );
        assert!(names.is_usable(LIBRARY).await);
        Ok(())
    }

    #[tokio::test]
    async fn a_full_scan_removes_entries_it_did_not_see_and_keeps_the_rest_test() -> TestResult {
        let fixture = Fixture::new()?;
        name_index_library(&fixture)?;
        let names = fixture.names().await;
        let service = fixture.service_with_names("UTC", 0, Vec::new(), names.clone()).await?;
        wait_scan(&service).await?;

        std::fs::remove_file(fixture.path("notes.txt"))?;
        std::fs::remove_dir_all(fixture.path("sub/inner"))?;
        std::fs::write(fixture.path("later.txt"), b"later")?;
        let finished = service.status(LIBRARY).await?.completed_at;
        service.scan(LIBRARY)?;
        wait_until(|| async { Ok(service.status(LIBRARY).await?.completed_at != finished) }).await?;
        assert_eq!(
            names.held(LIBRARY).await,
            sorted(vec!["/a.png:3", "/later.txt:1", "/pack.7z:2", "/pack.7z/inside.jpg:3", "/sub:0", "/sub/clip.mp4:4"])
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_range_scan_adds_the_entries_of_the_folder_it_enumerates_test() -> TestResult {
        let fixture = Fixture::new()?;
        name_index_library(&fixture)?;
        let names = fixture.names().await;
        let service = fixture.service_with_names("UTC", 0, Vec::new(), names.clone()).await?;
        wait_scan(&service).await?;

        std::fs::create_dir_all(fixture.path("new/deeper"))?;
        std::fs::write(fixture.path("new/deeper/file.txt"), b"x")?;
        std::fs::write(fixture.path("sub/added.png"), plain_png())?;
        service.changed(&changes(&["/new", "/sub/added.png"])).await;
        wait_until(|| async { Ok(names.held(LIBRARY).await.contains(&"/new/deeper/file.txt:1".to_string())) }).await?;
        wait_until(|| async { Ok(names.held(LIBRARY).await.contains(&"/sub/added.png:3".to_string())) }).await?;
        let held = names.held(LIBRARY).await;
        assert!(held.contains(&"/new:0".to_string()) && held.contains(&"/new/deeper:0".to_string()));
        assert!(held.contains(&"/sub/clip.mp4:4".to_string()), "the rest of the folder stays");
        Ok(())
    }

    #[tokio::test]
    async fn startup_scans_a_library_whose_name_index_is_not_usable_even_when_the_timeline_has_files_test() -> TestResult {
        let fixture = Fixture::new()?;
        name_index_library(&fixture)?;
        let service = fixture.service("UTC", 0).await?;
        wait_scan(&service).await?;
        drop(service);

        // The timeline index keeps its files, but this name index file is new.
        let fresh = Arc::new(NameIndex::open(&fixture.names.join("fresh")).await);
        fresh.verified().await;
        assert!(!fresh.is_usable(LIBRARY).await);
        let service = fixture.service_with_names("UTC", 0, Vec::new(), fresh.clone()).await?;
        service.start();
        wait_until(|| async { Ok(fresh.is_usable(LIBRARY).await) }).await?;
        assert_eq!(fresh.held(LIBRARY).await, expected_names());

        // With a usable index and timeline files, an interval of 0 starts nothing.
        drop(service);
        let service = fixture.service_with_names("UTC", 0, Vec::new(), fresh.clone()).await?;
        service.start();
        tokio::time::sleep(StdDuration::from_millis(300)).await;
        assert!(!service.status(LIBRARY).await?.running);
        Ok(())
    }

    #[tokio::test]
    async fn a_change_reaches_the_name_index_only_after_the_scan_that_is_listing_a_folder_test() -> TestResult {
        let fixture = Fixture::new()?;
        name_index_library(&fixture)?;
        let names = fixture.names().await;
        let service = fixture.service_with_names("UTC", 0, Vec::new(), names.clone()).await?;
        wait_scan(&service).await?;

        // The scan holds this lock while it lists a folder and queues its names; the daemon's own changes wait for it, so they always come after.
        let lock = service.scanner.lock(LIBRARY);
        let guard = lock.lock().await;
        let renaming = {
            let service = service.clone();
            tokio::spawn(async move { service.renamed(LIBRARY, "/notes.txt", "/moved.txt").await })
        };
        std::fs::remove_file(fixture.path("a.png"))?;
        let deleting = {
            let service = service.clone();
            tokio::spawn(async move { service.changed(&changes(&["/a.png"])).await })
        };
        tokio::time::sleep(StdDuration::from_millis(300)).await;
        assert!(!renaming.is_finished() && !deleting.is_finished());
        assert!(names.held(LIBRARY).await.contains(&"/notes.txt:1".to_string()), "nothing has reached the index yet");
        drop(guard);
        renaming.await??;
        deleting.await?;
        let held = names.held(LIBRARY).await;
        assert!(held.contains(&"/moved.txt:1".to_string()) && !held.contains(&"/notes.txt:1".to_string()), "{held:?}");
        assert!(!held.contains(&"/a.png:3".to_string()), "{held:?}");
        Ok(())
    }

    #[tokio::test]
    async fn a_scan_whose_scope_vanished_removes_it_from_the_name_index_test() -> TestResult {
        let fixture = Fixture::new()?;
        name_index_library(&fixture)?;
        let names = fixture.names().await;
        let service = fixture.service_with_names("UTC", 0, Vec::new(), names.clone()).await?;
        wait_scan(&service).await?;
        // The folder vanished after it was reported, so the range aggregation finds nothing to enumerate.
        std::fs::remove_dir_all(fixture.path("sub"))?;
        service.scoped_scan(&fixture.library(), "/sub").await?;
        assert_eq!(names.held(LIBRARY).await, sorted(vec!["/a.png:3", "/notes.txt:1", "/pack.7z:2", "/pack.7z/inside.jpg:3"]));
        Ok(())
    }

    /// CRC-32 of the ZIP format.
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = u32::MAX;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }

    /// Writes a ZIP whose entries are stored without compression.
    fn write_zip(path: &Path, entries: &[(&str, Vec<u8>)]) -> TestResult {
        let mut body = Vec::new();
        let mut directory = Vec::new();
        for (name, content) in entries {
            let offset = u32::try_from(body.len())?;
            let (crc, size, length) = (crc32(content), u32::try_from(content.len())?, u16::try_from(name.len())?);
            // 2 for "version needed", 0x0800 for UTF-8 names, 0 for "stored", and 1980-01-01 for the time.
            let common = [
                &20u16.to_le_bytes()[..],
                &0x0800u16.to_le_bytes(),
                &0u16.to_le_bytes(),
                &0u16.to_le_bytes(),
                &0x21u16.to_le_bytes(),
            ]
            .concat();
            let sizes = [&crc.to_le_bytes()[..], &size.to_le_bytes(), &size.to_le_bytes(), &length.to_le_bytes(), &0u16.to_le_bytes()].concat();
            body.extend_from_slice(b"PK\x03\x04");
            body.extend_from_slice(&common);
            body.extend_from_slice(&sizes);
            body.extend_from_slice(name.as_bytes());
            body.extend_from_slice(content);
            directory.extend_from_slice(b"PK\x01\x02");
            directory.extend_from_slice(&20u16.to_le_bytes());
            directory.extend_from_slice(&common);
            directory.extend_from_slice(&sizes);
            // No comment, disk 0, no internal or external attributes.
            directory.extend_from_slice(&[0; 2 + 2 + 2 + 4]);
            directory.extend_from_slice(&offset.to_le_bytes());
            directory.extend_from_slice(name.as_bytes());
        }
        let count = u16::try_from(entries.len())?;
        let mut file = body.clone();
        file.extend_from_slice(&directory);
        file.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        file.extend_from_slice(&count.to_le_bytes());
        file.extend_from_slice(&count.to_le_bytes());
        file.extend_from_slice(&u32::try_from(directory.len())?.to_le_bytes());
        file.extend_from_slice(&u32::try_from(body.len())?.to_le_bytes());
        file.extend_from_slice(&0u16.to_le_bytes());
        std::fs::write(path, file)?;
        Ok(())
    }

    /// The bytes of a ZIP, for putting it inside another.
    fn zip_bytes(fixture: &Fixture, entries: &[(&str, Vec<u8>)]) -> TestResult<Vec<u8>> {
        let path = fixture._dir.path().join("scratch.zip");
        write_zip(&path, entries)?;
        let bytes = std::fs::read(&path)?;
        std::fs::remove_file(&path)?;
        Ok(bytes)
    }

    /// A Library with a ZIP with nested folders, a 7z, a ZIP inside a ZIP, a ZIP with hidden folders, and an archive that cannot be opened.
    fn archive_library(fixture: &Fixture) -> TestResult {
        std::fs::create_dir(fixture.path("plain"))?;
        std::fs::write(fixture.path("plain/p.txt"), b"p")?;
        write_zip(
            &fixture.path("nested.zip"),
            &[("top.txt", b"t".to_vec()), ("a/b/c.jpg", exif_jpeg("2024:01:01 00:00:00")), ("a/d.txt", b"d".to_vec())],
        )?;
        write_7z(&fixture.path("pack.7z"), &[("x.jpg", exif_jpeg("2024:02:02 00:00:00")), ("dir/y.png", plain_png())])?;
        let inner = zip_bytes(fixture, &[("deep.txt", b"deep".to_vec()), ("f/g.png", plain_png())])?;
        write_zip(&fixture.path("outer.zip"), &[("inner.zip", inner)])?;
        write_zip(
            &fixture.path("hidden.zip"),
            &[
                ("visible.txt", b"v".to_vec()),
                (".secret/h.jpg", exif_jpeg("2024:03:03 00:00:00")),
                ("ok/.dot.txt", b"x".to_vec()),
                ("ok/seen.txt", b"s".to_vec()),
            ],
        )?;
        std::fs::write(fixture.path("broken.zip"), b"this is not an archive")?;
        Ok(())
    }

    /// What `archive_library` holds: every non-hidden Entry and folder, inside the archives that open, and the archives themselves as Entries.
    fn archive_library_names() -> Vec<String> {
        sorted(vec![
            "/plain:0",
            "/plain/p.txt:1",
            "/broken.zip:2",
            "/hidden.zip:2",
            "/hidden.zip/visible.txt:1",
            "/hidden.zip/ok:0",
            "/hidden.zip/ok/seen.txt:1",
            "/nested.zip:2",
            "/nested.zip/top.txt:1",
            "/nested.zip/a:0",
            "/nested.zip/a/b:0",
            "/nested.zip/a/b/c.jpg:3",
            "/nested.zip/a/d.txt:1",
            "/outer.zip:2",
            "/outer.zip/inner.zip:2",
            "/outer.zip/inner.zip/deep.txt:1",
            "/outer.zip/inner.zip/f:0",
            "/outer.zip/inner.zip/f/g.png:3",
            "/pack.7z:2",
            "/pack.7z/x.jpg:3",
            "/pack.7z/dir:0",
            "/pack.7z/dir/y.png:3",
        ])
    }

    /// The folder rows of `archive_library` that are an archive or inside one: the archives, and the folders inside them.
    fn archive_library_marks() -> Vec<String> {
        sorted(vec![
            "/broken.zip",
            "/hidden.zip",
            "/hidden.zip/ok",
            "/nested.zip",
            "/nested.zip/a",
            "/nested.zip/a/b",
            "/outer.zip",
            "/outer.zip/inner.zip",
            "/outer.zip/inner.zip/f",
            "/pack.7z",
            "/pack.7z/dir",
        ])
    }

    const ARCHIVE_FILES: usize = 5;

    #[tokio::test]
    async fn a_full_scan_holds_the_insides_of_every_archive_that_opens_with_the_mark_test() -> TestResult {
        let fixture = Fixture::new()?;
        archive_library(&fixture)?;
        let names = fixture.names().await;
        let service = fixture.service_with_names("UTC", 0, Vec::new(), names.clone()).await?;
        wait_scan(&service).await?;

        assert_eq!(names.held(LIBRARY).await, archive_library_names());
        assert_eq!(names.marked_folders(LIBRARY).await, archive_library_marks(), "no folder outside the archives is marked");
        for archive in ["/nested.zip", "/pack.7z", "/outer.zip", "/hidden.zip", "/broken.zip"] {
            assert!(
                names.archive_identity(LIBRARY, archive).await.is_some(),
                "{archive} has a record, even when it cannot be opened"
            );
        }
        assert!(
            names.archive_identity(LIBRARY, "/outer.zip/inner.zip").await.is_none(),
            "a nested archive has no record of its own"
        );
        assert_eq!(service.scanner.take_archive_reads(), (ARCHIVE_FILES, 0));
        Ok(())
    }

    #[tokio::test]
    async fn the_insides_stop_at_the_nested_depth_limit_test() -> TestResult {
        let fixture = Fixture::new()?;
        // The limit is 4, so the archive at the fourth depth is opened and the fifth is held as an Entry without contents.
        let mut inside = zip_bytes(&fixture, &[("deepest.txt", b"x".to_vec())])?;
        for level in (2..=5).rev() {
            inside = zip_bytes(&fixture, &[(format!("a{level}.zip").as_str(), inside)])?;
        }
        std::fs::write(fixture.path("a1.zip"), inside)?;
        let names = fixture.names().await;
        let service = fixture.service_with_names("UTC", 0, Vec::new(), names.clone()).await?;
        wait_scan(&service).await?;
        assert_eq!(
            names.held(LIBRARY).await,
            sorted(vec![
                "/a1.zip:2",
                "/a1.zip/a2.zip:2",
                "/a1.zip/a2.zip/a3.zip:2",
                "/a1.zip/a2.zip/a3.zip/a4.zip:2",
                "/a1.zip/a2.zip/a3.zip/a4.zip/a5.zip:2"
            ]),
        );
        Ok(())
    }

    #[tokio::test]
    async fn an_unchanged_archive_is_not_read_again_and_a_replaced_one_is_read_alone_test() -> TestResult {
        let fixture = Fixture::new()?;
        archive_library(&fixture)?;
        let names = fixture.names().await;
        let service = fixture.service_with_names("UTC", 0, Vec::new(), names.clone()).await?;
        wait_scan(&service).await?;
        assert_eq!(service.scanner.take_archive_reads(), (ARCHIVE_FILES, 0));

        wait_scan(&service).await?;
        assert_eq!(
            service.scanner.take_archive_reads(),
            (0, 0),
            "no archive is read, neither for the timeline nor for the name index"
        );
        assert_eq!(names.held(LIBRARY).await, archive_library_names(), "the rows inside the archives are kept");
        assert_eq!(names.marked_folders(LIBRARY).await, archive_library_marks());

        // The archive is replaced by another file, so its rows are exactly the new contents.
        write_7z(&fixture.path("pack.7z"), &[("new.png", plain_png()), ("more/deeper/other.txt", b"o".to_vec())])?;
        wait_scan(&service).await?;
        assert_eq!(service.scanner.take_archive_reads(), (1, 0), "the replaced archive alone is read");
        let mut expected = archive_library_names().into_iter().filter(|entry| !entry.starts_with("/pack.7z/")).collect::<Vec<_>>();
        expected.extend(["/pack.7z/new.png:3", "/pack.7z/more:0", "/pack.7z/more/deeper:0", "/pack.7z/more/deeper/other.txt:1"].map(str::to_string));
        expected.sort();
        assert_eq!(names.held(LIBRARY).await, expected);
        assert!(names.marked_folders(LIBRARY).await.contains(&"/pack.7z/more/deeper".to_string()));
        assert!(!names.marked_folders(LIBRARY).await.contains(&"/pack.7z/dir".to_string()));
        Ok(())
    }

    #[tokio::test]
    async fn a_rebuilt_name_index_is_filled_by_reading_for_names_alone_test() -> TestResult {
        let fixture = Fixture::new()?;
        archive_library(&fixture)?;
        let service = fixture.service("UTC", 0).await?;
        wait_scan(&service).await?;
        drop(service);

        // The timeline index keeps every archive, but this name index file is new.
        let fresh = Arc::new(NameIndex::open(&fixture.names.join("fresh")).await);
        fresh.verified().await;
        let service = fixture.service_with_names("UTC", 0, Vec::new(), fresh.clone()).await?;
        service.scanner.take_archive_reads();
        service.scan(LIBRARY)?;
        wait_until(|| async { Ok(fresh.is_usable(LIBRARY).await) }).await?;
        wait_idle(&service, LIBRARY).await?;

        assert_eq!(service.scanner.take_archive_reads(), (0, ARCHIVE_FILES), "every archive is read for the name index alone");
        assert_eq!(fresh.held(LIBRARY).await, archive_library_names());
        assert_eq!(fresh.marked_folders(LIBRARY).await, archive_library_marks());

        // With the records in place, the next aggregation reads nothing.
        wait_scan(&service).await?;
        assert_eq!(service.scanner.take_archive_reads(), (0, 0));
        Ok(())
    }

    #[tokio::test]
    async fn deleting_an_archive_or_a_folder_that_holds_one_removes_its_rows_and_record_test() -> TestResult {
        let fixture = Fixture::new()?;
        archive_library(&fixture)?;
        std::fs::create_dir(fixture.path("shelf"))?;
        write_zip(&fixture.path("shelf/in.zip"), &[("s.txt", b"s".to_vec())])?;
        let names = fixture.names().await;
        let service = fixture.service_with_names("UTC", 0, Vec::new(), names.clone()).await?;
        wait_scan(&service).await?;
        assert!(names.held(LIBRARY).await.contains(&"/shelf/in.zip/s.txt:1".to_string()));

        std::fs::remove_file(fixture.path("nested.zip"))?;
        std::fs::remove_dir_all(fixture.path("shelf"))?;
        service.changed(&changes(&["/nested.zip", "/shelf"])).await;
        let held = names.held(LIBRARY).await;
        assert!(!held.iter().any(|entry| entry.starts_with("/nested.zip") || entry.starts_with("/shelf")), "{held:?}");
        for gone in ["/nested.zip", "/shelf/in.zip"] {
            assert!(names.archive_identity(LIBRARY, gone).await.is_none(), "{gone} keeps no record");
        }
        assert!(
            names
                .marked_folders(LIBRARY)
                .await
                .iter()
                .all(|path| !path.starts_with("/nested.zip") && !path.starts_with("/shelf"))
        );
        assert!(names.archive_identity(LIBRARY, "/pack.7z").await.is_some(), "the other archives keep theirs");
        Ok(())
    }

    #[tokio::test]
    async fn renaming_or_moving_archives_reassigns_their_rows_and_records_test() -> TestResult {
        let fixture = Fixture::new()?;
        archive_library(&fixture)?;
        std::fs::create_dir_all(fixture.path("shelf"))?;
        std::fs::create_dir_all(fixture.path("dest"))?;
        write_zip(&fixture.path("shelf/in.zip"), &[("s.txt", b"s".to_vec())])?;
        let names = fixture.names().await;
        let service = fixture.service_with_names("UTC", 0, Vec::new(), names.clone()).await?;
        wait_scan(&service).await?;
        service.scanner.take_archive_reads();

        // An archive renamed, and a folder that holds an archive moved.
        std::fs::rename(fixture.path("nested.zip"), fixture.path("renamed.zip"))?;
        service.renamed(LIBRARY, "/nested.zip", "/renamed.zip").await?;
        std::fs::rename(fixture.path("shelf"), fixture.path("dest/shelf"))?;
        service.renamed(LIBRARY, "/shelf", "/dest/shelf").await?;

        let held = names.held(LIBRARY).await;
        for moved in ["/renamed.zip/a/b/c.jpg:3", "/renamed.zip/top.txt:1", "/dest/shelf/in.zip/s.txt:1"] {
            assert!(held.contains(&moved.to_string()), "{moved} in {held:?}");
        }
        assert!(!held.iter().any(|entry| entry.starts_with("/nested.zip") || entry.starts_with("/shelf/")), "{held:?}");
        assert!(names.archive_identity(LIBRARY, "/nested.zip").await.is_none());
        let marked = names.marked_folders(LIBRARY).await;
        assert!(
            marked.contains(&"/renamed.zip/a/b".to_string()) && marked.contains(&"/dest/shelf/in.zip".to_string()),
            "{marked:?}"
        );

        // The records follow with the identities of the new paths, so the next aggregation reads no archive.
        service.changed(&changes(&["/nested.zip", "/renamed.zip", "/shelf", "/dest/shelf"])).await;
        tokio::time::sleep(StdDuration::from_millis(500)).await;
        wait_scan(&service).await?;
        assert_eq!(service.scanner.take_archive_reads(), (0, 0));
        let held = names.held(LIBRARY).await;
        assert!(held.contains(&"/renamed.zip/a/b/c.jpg:3".to_string()) && held.contains(&"/dest/shelf/in.zip/s.txt:1".to_string()));
        Ok(())
    }

    #[tokio::test]
    async fn renaming_an_archive_the_index_holds_no_record_of_creates_none_test() -> TestResult {
        let fixture = Fixture::new()?;
        archive_library(&fixture)?;
        let names = fixture.names().await;
        let service = fixture.service_with_names("UTC", 0, Vec::new(), names.clone()).await?;
        wait_scan(&service).await?;
        names.forget_archive(LIBRARY, "/pack.7z").await;

        std::fs::rename(fixture.path("pack.7z"), fixture.path("pack2.7z"))?;
        service.renamed(LIBRARY, "/pack.7z", "/pack2.7z").await?;
        assert!(names.archive_identity(LIBRARY, "/pack2.7z").await.is_none(), "renaming creates no record");

        // So the next aggregation reads it for the name index, and for it alone.
        service.scanner.take_archive_reads();
        wait_scan(&service).await?;
        assert_eq!(service.scanner.take_archive_reads(), (0, 1));
        assert!(names.archive_identity(LIBRARY, "/pack2.7z").await.is_some());
        Ok(())
    }

    #[tokio::test]
    async fn a_rename_whose_archive_cannot_be_read_forgets_its_record_test() -> TestResult {
        let fixture = Fixture::new()?;
        archive_library(&fixture)?;
        let names = fixture.names().await;
        let service = fixture.service_with_names("UTC", 0, Vec::new(), names.clone()).await?;
        wait_scan(&service).await?;

        // The file is not at the destination, so its identity cannot be recomputed.
        service.renamed(LIBRARY, "/pack.7z", "/missing.7z").await?;
        assert!(names.held(LIBRARY).await.contains(&"/missing.7z/x.jpg:3".to_string()), "the rows moved");
        assert!(names.archive_identity(LIBRARY, "/missing.7z").await.is_none(), "the record of the old identity is dropped");
        Ok(())
    }

    #[tokio::test]
    async fn an_archive_that_a_sweep_or_a_hidden_name_removed_is_read_again_when_it_returns_test() -> TestResult {
        let fixture = Fixture::new()?;
        archive_library(&fixture)?;
        let names = fixture.names().await;
        let service = fixture.service_with_names("UTC", 0, Vec::new(), names.clone()).await?;
        wait_scan(&service).await?;
        let original = std::fs::read(fixture.path("pack.7z"))?;

        // An external delete is swept by the next full aggregation, with the record.
        std::fs::remove_file(fixture.path("pack.7z"))?;
        wait_scan(&service).await?;
        assert!(!names.held(LIBRARY).await.iter().any(|entry| entry.starts_with("/pack.7z")));
        assert!(names.archive_identity(LIBRARY, "/pack.7z").await.is_none());
        std::fs::write(fixture.path("pack.7z"), &original)?;
        service.scanner.take_archive_reads();
        wait_scan(&service).await?;
        assert!(names.held(LIBRARY).await.contains(&"/pack.7z/x.jpg:3".to_string()), "the returned archive is read again");
        assert!(names.archive_identity(LIBRARY, "/pack.7z").await.is_some());

        // A move to a hidden name removes them too, and the archive is read when it comes back.
        std::fs::rename(fixture.path("pack.7z"), fixture.path(".pack.7z"))?;
        service.renamed(LIBRARY, "/pack.7z", "/.pack.7z").await?;
        assert!(!names.held(LIBRARY).await.iter().any(|entry| entry.starts_with("/pack.7z")));
        assert!(names.archive_identity(LIBRARY, "/pack.7z").await.is_none() && names.archive_identity(LIBRARY, "/.pack.7z").await.is_none());
        std::fs::rename(fixture.path(".pack.7z"), fixture.path("pack.7z"))?;
        service.renamed(LIBRARY, "/.pack.7z", "/pack.7z").await?;
        wait_scan(&service).await?;
        assert!(names.held(LIBRARY).await.contains(&"/pack.7z/x.jpg:3".to_string()));
        assert!(names.archive_identity(LIBRARY, "/pack.7z").await.is_some());
        Ok(())
    }

    fn skip_without_ffmpeg() -> bool {
        let available = ["ffmpeg", "ffprobe"].iter().all(|program| {
            std::process::Command::new(program)
                .arg("-version")
                .output()
                .map(|output| output.status.success())
                .unwrap_or(false)
        });
        if !available {
            assert!(std::env::var_os("PXNA_REQUIRE_FFMPEG").is_none(), "ffmpeg and ffprobe are required in CI");
            eprintln!("skipped: ffmpeg or ffprobe is not available on PATH");
        }
        !available
    }

    /// コンテナの `creation_time` を指定した、短い動画を作る。
    fn write_video(path: &Path, creation_time: Option<&str>) -> TestResult {
        let mut command = std::process::Command::new("ffmpeg");
        command.args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=black:s=64x64:d=0.2"]);
        if let Some(creation_time) = creation_time {
            command.arg("-metadata").arg(format!("creation_time={creation_time}"));
        }
        let status = command.arg(path).status()?;
        assert!(status.success());
        Ok(())
    }

    #[tokio::test]
    async fn videos_use_creation_time_and_fall_back_to_the_modified_time_test() -> TestResult {
        if skip_without_ffmpeg() {
            return Ok(());
        }
        let fixture = Fixture::new()?;
        write_video(&fixture.path("tagged.mp4"), Some("2022-03-04T05:06:07Z"))?;
        set_modified(&fixture.path("tagged.mp4"), T_2025_01_02)?;
        write_video(&fixture.path("untagged.mkv"), None)?;
        set_modified(&fixture.path("untagged.mkv"), T_2024_01_02)?;

        let service = fixture.service("Asia/Tokyo", 0).await?;
        wait_scan(&service).await?;
        let entries = listed(&service).await?;
        assert_eq!(
            entries.iter().map(|(path, date, source)| (path.as_str(), date.as_str(), *source)).collect::<Vec<_>>(),
            [
                ("/untagged.mkv", "2024-01-02T12:04:05", TimelineDateSource::Modified),
                ("/tagged.mp4", "2022-03-04T14:06:07", TimelineDateSource::CreationTime),
            ],
            "creation_time も更新日時も、設定のタイムゾーンの日時に直す"
        );
        Ok(())
    }

    async fn rows_of(service: &Arc<TimelineService>, library: &str) -> TestResult<Vec<String>> {
        let page = service.page(&[library.to_string()], &TimelineAnchor::Newest, 100).await?;
        let mut paths = page.rows.iter().map(|listed| listed.row.path.clone()).collect::<Vec<_>>();
        paths.sort();
        Ok(paths)
    }

    fn at(path: PathBuf, views: &[(&str, &str)]) -> crate::service::mutation::ChangeEndpoint {
        crate::service::mutation::ChangeEndpoint {
            path,
            views: views
                .iter()
                .map(|(library, path)| crate::service::mutation::LibraryView {
                    library: library.to_string(),
                    path: path.to_string(),
                })
                .collect(),
        }
    }

    /// Two Libraries, one rooted at the folder `sub` of the other, with the image `sub/a.png` seen by both.
    async fn nested_fixture() -> TestResult<(Fixture, Arc<TimelineService>, Arc<NameIndex>)> {
        let fixture = Fixture::new()?;
        std::fs::create_dir(fixture.path("sub"))?;
        std::fs::write(fixture.path("sub/a.png"), plain_png())?;
        std::fs::write(fixture.path("b.png"), plain_png())?;
        set_modified(&fixture.path("sub/a.png"), T_2024_01_02)?;
        set_modified(&fixture.path("b.png"), T_2025_01_02)?;
        let names = fixture.names().await;
        let service = fixture
            .service_with_libraries("UTC", 0, Vec::new(), names.clone(), &[fixture.library(), fixture.nested_library()])
            .await?;
        for library in [LIBRARY, NESTED] {
            service.scan(library)?;
            wait_idle(&service, library).await?;
        }
        assert_eq!(rows_of(&service, LIBRARY).await?, ["/b.png", "/sub/a.png"]);
        assert_eq!(rows_of(&service, NESTED).await?, ["/a.png"]);
        assert!(names.held(LIBRARY).await.contains(&"/sub/a.png:3".to_string()));
        assert!(names.held(NESTED).await.contains(&"/a.png:3".to_string()));
        Ok((fixture, service, names))
    }

    #[tokio::test]
    async fn mutation_observers_timeline_removes_rows_of_every_view_when_a_deletion_arrives_test() -> TestResult {
        use crate::service::mutation::{LibraryChange, LibraryChangeObserver as _, TimelineObserver};

        let (fixture, service, names) = nested_fixture().await?;
        let mut observer = TimelineObserver::new(service.clone());
        let mut state = Default::default();
        let endpoint = at(fixture.path("sub/a.png"), &[(NESTED, "/a.png"), (LIBRARY, "/sub/a.png")]);

        // A later write put a file at the same path again. The deletion still removes the rows of the file it deleted.
        observer.on_change(&mut state, &LibraryChange::FileDeleted(endpoint.clone())).await;
        assert_eq!(rows_of(&service, LIBRARY).await?, ["/b.png"]);
        assert_eq!(rows_of(&service, NESTED).await?, Vec::<String>::new());
        assert!(
            !names.held(LIBRARY).await.contains(&"/sub/a.png:3".to_string()),
            "the name index of the outer Library drops the name"
        );
        assert!(!names.held(NESTED).await.contains(&"/a.png:3".to_string()), "and so does the one of the nested Library");
        assert!(names.held(LIBRARY).await.contains(&"/b.png:3".to_string()), "an unrelated name stays");

        // The new file is added by range aggregation once the operation completes.
        observer.on_change(&mut state, &LibraryChange::FileCreated(endpoint)).await;
        observer.on_complete(state).await;
        wait_until(|| async { Ok(rows_of(&service, NESTED).await? == ["/a.png"] && rows_of(&service, LIBRARY).await? == ["/b.png", "/sub/a.png"]) }).await?;
        wait_until(|| async { Ok(names.held(NESTED).await.contains(&"/a.png:3".to_string())) }).await
    }

    #[tokio::test]
    async fn mutation_observers_timeline_rekeys_a_move_across_a_root_boundary_test() -> TestResult {
        use crate::service::mutation::{LibraryChange, LibraryChangeObserver as _, TimelineObserver};

        let (fixture, service, names) = nested_fixture().await?;
        std::fs::rename(fixture.path("sub/a.png"), fixture.path("c.png"))?;
        let mut observer = TimelineObserver::new(service.clone());
        let mut state = Default::default();
        let change = LibraryChange::Moved {
            from: at(fixture.path("sub/a.png"), &[(LIBRARY, "/sub/a.png"), (NESTED, "/a.png")]),
            to: at(fixture.path("c.png"), &[(LIBRARY, "/c.png")]),
            folder: false,
            replaced: false,
        };

        observer.on_change(&mut state, &change).await;
        assert_eq!(
            rows_of(&service, NESTED).await?,
            Vec::<String>::new(),
            "a Library that no longer sees the file loses its rows"
        );
        assert_eq!(rows_of(&service, LIBRARY).await?, ["/b.png", "/c.png"], "a Library that sees both ends rekeys its rows");
        let held = names.held(LIBRARY).await;
        assert!(held.contains(&"/c.png:3".to_string()) && !held.contains(&"/sub/a.png:3".to_string()), "and its names");
        assert!(!names.held(NESTED).await.contains(&"/a.png:3".to_string()), "while the nested Library loses the name");
        observer.on_complete(state).await;
        wait_until(|| async { Ok(rows_of(&service, LIBRARY).await? == ["/b.png", "/c.png"]) }).await
    }
}
