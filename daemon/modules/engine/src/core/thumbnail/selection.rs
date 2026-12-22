use std::{
    collections::HashMap,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use futures::StreamExt as _;
use jiff::{SignedDuration, Timestamp};
use tracing::{Instrument as _, Span, field::Empty};

use crate::{
    base::util::SingleFlight,
    core::{media::MediaKind, work::WorkClass},
    perf_span,
    prelude::*,
    service::{ArchiveIdentity, ResolvedStoragePath},
};

const CAPACITY: usize = 4096;
const TTL: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Version {
    Local(Timestamp),
    Archive(ArchiveIdentity),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct SelectionKey {
    path: NestedPathBuf,
    version: Option<Version>,
}

struct CachedSelection {
    key: SelectionKey,
    path: Option<String>,
    inserted: Instant,
    accessed: u64,
}

/// Held results and the running lookups, under one lock, so that an invalidation reaches both at once.
#[derive(Default)]
struct SelectionState {
    entries: HashMap<NestedPathBuf, CachedSelection>,
    /// The lookup allowed to publish for each target. An invalidation removes it, so a lookup that started before the change cannot publish.
    running: HashMap<NestedPathBuf, u64>,
    next_lookup: u64,
    access: u64,
}

/// The registration of a running lookup, dropped when the lookup ends however it ends.
struct Lookup {
    state: Arc<Mutex<SelectionState>>,
    path: NestedPathBuf,
    id: u64,
}

impl Lookup {
    fn start(state: &Arc<Mutex<SelectionState>>, path: &NestedPathBuf) -> Self {
        let mut locked = state.lock();
        locked.next_lookup += 1;
        let id = locked.next_lookup;
        locked.running.insert(path.clone(), id);
        Self {
            state: state.clone(),
            path: path.clone(),
            id,
        }
    }
}

impl Drop for Lookup {
    fn drop(&mut self) {
        let mut state = self.state.lock();
        if state.running.get(&self.path) == Some(&self.id) {
            state.running.remove(&self.path);
        }
    }
}

/// 代表の位置だけを短く保持する。画像と候補の属性は保持しない。
pub(super) struct RepresentativeSelection {
    state: Arc<Mutex<SelectionState>>,
    flights: SingleFlight<SelectionKey, Option<String>>,
    // omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
    #[cfg(test)]
    scans: Arc<std::sync::atomic::AtomicUsize>,
}

impl RepresentativeSelection {
    // omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
    #[cfg(test)]
    pub(super) fn scan_count(&self) -> usize {
        self.scans.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(SelectionState::default())),
            flights: SingleFlight::new(),
            // omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
            #[cfg(test)]
            scans: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }

    /// Forgets what a change at the physical `path` can have changed: the folder it is in, and the folder, archive or archive content at or under it.
    /// A folder next to it, or one whose name only starts like it, keeps its selection.
    pub fn changed(&self, path: &Path) {
        let parent = path.parent();
        self.forget(|target| {
            let mut segments = target.iter();
            let outer = Path::new(segments.next().unwrap_or_default());
            outer.starts_with(path) || (target.rank() == 0 && Some(outer) == parent)
        });
    }

    /// Forgets the selection of one target, and the lookup running for it.
    pub fn forget_target(&self, target: &NestedPathBuf) {
        self.forget(|candidate| candidate == target);
    }

    fn forget(&self, affected: impl Fn(&NestedPathBuf) -> bool) {
        let mut state = self.state.lock();
        state.entries.retain(|target, _| !affected(target));
        state.running.retain(|target, _| !affected(target));
        // Registered flights go too, so that a request after the change starts a lookup of its own instead of joining one that began before it.
        self.flights.forget(|key| affected(&key.path));
    }

    async fn version(folder: &ResolvedStoragePath, class: WorkClass) -> Result<Option<Version>> {
        if let Some(identity) = folder.archive_identity() {
            return Ok(Some(Version::Archive(identity)));
        }
        let entry = folder.get_listing_entry(class).await?;
        Ok(entry
            .meta
            .modified
            .filter(|modified| Timestamp::now() - *modified >= SignedDuration::from_secs(2))
            .map(Version::Local))
    }

    pub async fn select(&self, folder: &ResolvedStoragePath, class: WorkClass) -> Result<ResolvedStoragePath> {
        self.select_traced(folder, class)
            .instrument(perf_span!("representative_selection", cache_hit = Empty))
            .await
    }

    async fn select_traced(&self, folder: &ResolvedStoragePath, class: WorkClass) -> Result<ResolvedStoragePath> {
        let key = SelectionKey {
            path: folder.path().to_nested_path_buf(),
            version: Self::version(folder, class).await?,
        };
        if let Some(path) = self.state.lock().get(&key, Instant::now()) {
            Span::current().record("cache_hit", true);
            return Self::target(folder, path);
        }
        Span::current().record("cache_hit", false);

        let (state, owned, flight_key) = (self.state.clone(), folder.clone(), key.clone());
        // omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
        #[cfg(test)]
        let scans = self.scans.clone();
        let result = self
            .flights
            .run(key, async move {
                let lookup = Lookup::start(&state, &flight_key.path);
                // 登録直前に別の flight が公開した場合も、再走査しない。
                if let Some(path) = state.lock().get(&flight_key, Instant::now()) {
                    return Ok(path);
                }
                // omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
                #[cfg(test)]
                scans.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let best = Self::scan(&owned, class).await?;
                let current_version = Self::version(&owned, class).await?;
                if flight_key.version.is_some() && current_version == flight_key.version {
                    let mut state = state.lock();
                    if state.running.get(&lookup.path) == Some(&lookup.id) {
                        state.put(flight_key, best.clone(), Instant::now());
                    }
                }
                Ok(best)
            })
            .await?;
        Self::target(folder, (*result).clone())
    }

    /// 直下の画像と動画から、自然順で最初の名前を選ぶ。
    async fn scan(folder: &ResolvedStoragePath, class: WorkClass) -> Result<Option<String>> {
        let span = perf_span!("representative_scan", entry_count = Empty, has_candidate = Empty);
        async {
            let mut entries = folder.find_entry_summaries(class).await?;
            let mut best: Option<String> = None;
            let mut count = 0_u64;
            while let Some(entry) = entries.next().await {
                let entry = entry?;
                count += 1;
                let inner = entry.path.iter().last().unwrap_or_default();
                let name = inner.rsplit(['/', '\\']).next().unwrap_or_default();
                if entry.kind != FsEntryKind::File || name.starts_with('.') || MediaKind::of_name(name).is_none() {
                    continue;
                }
                if best
                    .as_ref()
                    .is_none_or(|current| NaturalOrder::compare(name, current.rsplit(['/', '\\']).next().unwrap_or_default()).is_lt())
                {
                    best = Some(inner.to_string());
                }
            }
            Span::current().record("entry_count", count).record("has_candidate", best.is_some());
            Ok(best)
        }
        .instrument(span)
        .await
    }

    fn target(folder: &ResolvedStoragePath, path: Option<String>) -> Result<ResolvedStoragePath> {
        match path {
            Some(path) => folder.at(&path),
            None => Err(Error::new(ErrorKind::NotFound).with_internal_message(format!("no image or video in: {}", folder.path()))),
        }
    }
}

impl SelectionState {
    fn get(&mut self, key: &SelectionKey, now: Instant) -> Option<Option<String>> {
        key.version.as_ref()?;
        self.access += 1;
        let entry = self.entries.get_mut(&key.path)?;
        if entry.key != *key || now.duration_since(entry.inserted) >= TTL {
            return None;
        }
        entry.accessed = self.access;
        Some(entry.path.clone())
    }

    fn put(&mut self, key: SelectionKey, path: Option<String>, now: Instant) {
        self.access += 1;
        self.entries.insert(
            key.path.clone(),
            CachedSelection {
                key,
                path,
                inserted: now,
                accessed: self.access,
            },
        );
        while self.entries.len() > CAPACITY {
            let oldest = self.entries.iter().min_by_key(|(_, value)| value.accessed).map(|(key, _)| key.clone()).unwrap();
            self.entries.remove(&oldest);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        core::nfs::FileStorageLocal,
        service::{ArchiveRuntime, StorageService, WorkBudget},
    };
    use omnius_core_base::{
        clock::ClockUtc,
        tsid::{TsidProvider, TsidProviderImpl},
    };
    use rand::{SeedableRng as _, rngs::ChaCha20Rng};
    use std::{path::Path, str::FromStr, sync::atomic::Ordering, time::SystemTime};
    use testresult::TestResult;

    fn service() -> (Arc<StorageService>, Arc<WorkBudget>) {
        let ids: Arc<Mutex<dyn TsidProvider + Send + Sync>> = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16)));
        let budget = Arc::new(WorkBudget::default());
        let runtime = ArchiveRuntime::new(Default::default(), budget.clone()).unwrap();
        let fs = StorageService::new(Arc::new(FileStorageLocal::new(ids, budget.clone())), Arc::new(runtime));
        (Arc::new(fs), budget)
    }
    fn old(path: &Path, seconds: u64) -> TestResult {
        filetime::set_file_mtime(path, filetime::FileTime::from_unix_time(seconds as i64, 0))?;
        Ok(())
    }
    async fn folder(fs: &StorageService, path: &Path) -> TestResult<ResolvedStoragePath> {
        Ok(fs.resolve_entry(&NestedPathBuf::try_from(path)?, WorkClass::Foreground).await?)
    }
    fn key(name: &str) -> SelectionKey {
        SelectionKey {
            path: NestedPathBuf::from_str(name).unwrap(),
            version: Some(Version::Local(Timestamp::from_second(100).unwrap())),
        }
    }

    #[test]
    fn bounded_positive_negative_lru_ttl_and_version_test() {
        let mut state = SelectionState::default();
        let now = Instant::now();
        state.put(key("/negative"), None, now);
        assert_eq!(state.get(&key("/negative"), now), Some(None));
        for i in 0..CAPACITY - 1 {
            state.put(key(&format!("/{i}")), Some("image.png".into()), now);
        }
        assert!(state.get(&key("/negative"), now + Duration::from_secs(29)).is_some());
        state.put(key("/last"), None, now);
        assert_eq!(state.entries.len(), CAPACITY);
        assert!(state.get(&key("/0"), now).is_none());
        assert_eq!(state.get(&key("/negative"), now + TTL), None, "hit で TTL は延長しない");
        let mut changed = key("/last");
        changed.version = None;
        assert_eq!(state.get(&changed, now), None);
        changed.version = Some(Version::Archive(ArchiveIdentity::from_local(
            "/a",
            &crate::service::SourceFingerprint { size: 1, mtime_s: 1, mtime_ns: 0 },
        )));
        assert_eq!(state.get(&changed, now), None);
    }

    #[tokio::test]
    async fn positive_negative_natural_hidden_link_mtime_and_own_change_test() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (fs, _) = service();
        let cache = RepresentativeSelection::new();
        std::fs::create_dir(dir.path().join("sub"))?;
        std::fs::write(dir.path().join("sub/0.png"), b"x")?;
        std::fs::write(dir.path().join(".0.png"), b"x")?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(".0.png", dir.path().join("0.png"))?;
        old(dir.path(), 100)?;
        let folder = folder(&fs, dir.path()).await?;
        for _ in 0..2 {
            assert_eq!(cache.select(&folder, WorkClass::Foreground).await.err().unwrap().kind(), &ErrorKind::NotFound);
        }
        assert_eq!(cache.scans.load(Ordering::SeqCst), 1);
        std::fs::write(dir.path().join("10.png"), b"x")?;
        std::fs::write(dir.path().join("2.png"), b"x")?;
        old(dir.path(), 101)?;
        for _ in 0..2 {
            let selected = cache.select(&folder, WorkClass::Foreground).await?;
            assert_eq!(selected.path().as_str().rsplit(['/', '\\']).next(), Some("2.png"));
        }
        assert_eq!(cache.scans.load(Ordering::SeqCst), 2);
        cache.changed(&dir.path().join("2.png"));
        cache.select(&folder, WorkClass::Foreground).await?;
        assert_eq!(cache.scans.load(Ordering::SeqCst), 3);
        filetime::set_file_mtime(dir.path(), filetime::FileTime::from_system_time(SystemTime::now() + Duration::from_secs(60)))?;
        cache.select(&folder, WorkClass::Foreground).await?;
        cache.select(&folder, WorkClass::Foreground).await?;
        assert_eq!(cache.scans.load(Ordering::SeqCst), 5, "未来/直近の版は保持しない");
        Ok(())
    }

    #[tokio::test]
    async fn selection_invalidation_a_flight_started_before_a_change_does_not_publish_test() -> TestResult {
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("a.png"), b"x")?;
        old(dir.path(), 100)?;
        let (fs, budget) = service();
        let cache = Arc::new(RepresentativeSelection::new());
        let folder = folder(&fs, dir.path()).await?;
        // Hold every stream permit so that the scan stops after it starts and the flight stays in flight.
        let mut permits = Vec::new();
        for _ in 0..12 {
            permits.push(budget.streams().ticket(WorkClass::Foreground).acquire().await?);
        }
        let first = {
            let (cache, folder) = (cache.clone(), folder.clone());
            tokio::spawn(async move { cache.select(&folder, WorkClass::Foreground).await })
        };
        while cache.scans.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
        cache.changed(&dir.path().join("a.png"));
        permits.clear();

        let selected = first.await??;
        assert_eq!(selected.path().as_str().rsplit(['/', '\\']).next(), Some("a.png"));
        assert!(
            cache.state.lock().entries.is_empty(),
            "a flight started before the invalidation must not publish its result"
        );

        cache.select(&folder, WorkClass::Foreground).await?;
        assert_eq!(cache.scans.load(Ordering::SeqCst), 2, "the invalidated result was not cached");
        assert_eq!(cache.state.lock().entries.len(), 1);

        let after = cache.scans.load(Ordering::SeqCst);
        let tasks = (0..8).map(|_| {
            let (cache, folder) = (cache.clone(), folder.clone());
            tokio::spawn(async move { cache.select(&folder, WorkClass::Foreground).await })
        });
        for result in futures::future::join_all(tasks).await {
            result??;
        }
        assert_eq!(cache.scans.load(Ordering::SeqCst), after, "the published selection is shared without another scan");
        Ok(())
    }

    #[tokio::test]
    async fn uncached_concurrent_waiters_share_selection_after_first_is_cancelled_test() -> TestResult {
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("a.png"), b"x")?;
        old(dir.path(), 100)?;
        let (fs, budget) = service();
        let cache = RepresentativeSelection::new();
        let folder = folder(&fs, dir.path()).await?;
        let mut permits = Vec::new();
        for _ in 0..12 {
            permits.push(budget.streams().ticket(WorkClass::Foreground).acquire().await?);
        }
        let mut first = Box::pin(cache.select(&folder, WorkClass::Foreground));
        assert!(futures::poll!(&mut first).is_pending());
        while cache.scan_count() == 0 {
            assert!(futures::poll!(&mut first).is_pending());
            tokio::task::yield_now().await;
        }
        let mut rest = (0..4).map(|_| Box::pin(cache.select(&folder, WorkClass::Foreground))).collect::<Vec<_>>();
        for waiter in &mut rest {
            assert!(futures::poll!(waiter).is_pending());
        }
        drop(first);
        permits.clear();
        for value in futures::future::join_all(rest).await {
            value?;
        }
        assert_eq!(cache.scan_count(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn failed_scan_is_not_cached_test() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (fs, _) = service();
        let cache = RepresentativeSelection::new();
        #[cfg(unix)]
        let socket = std::os::unix::net::UnixListener::bind(dir.path().join("socket"))?;
        old(dir.path(), 100)?;
        let folder = folder(&fs, dir.path()).await?;
        #[cfg(unix)]
        {
            assert_eq!(cache.select(&folder, WorkClass::Foreground).await.err().unwrap().kind(), &ErrorKind::UnsupportedType);
            assert!(cache.state.lock().entries.is_empty());
            drop(socket);
            std::fs::remove_file(dir.path().join("socket"))?;
        }
        std::fs::write(dir.path().join("a.png"), b"x")?;
        old(dir.path(), 100)?;
        cache.select(&folder, WorkClass::Foreground).await?;
        Ok(())
    }

    /// A folder `name` under `root` with one image and an old modification time, so that its selection is held.
    fn album(root: &Path, name: &str) -> TestResult<std::path::PathBuf> {
        let path = root.join(name);
        std::fs::create_dir_all(&path)?;
        std::fs::write(path.join("a.png"), b"x")?;
        old(&path, 100)?;
        Ok(path)
    }

    #[tokio::test]
    async fn selection_invalidation_forgets_the_paths_a_change_touches_and_keeps_the_others_test() -> TestResult {
        let root = tempfile::tempdir()?;
        let (fs, _) = service();
        let cache = RepresentativeSelection::new();
        let sibling = album(root.path(), "album")?;
        let prefix_sibling = album(root.path(), "albumx")?;
        let unrelated = album(root.path(), "other")?;
        let inner = album(&sibling, "inner")?;
        old(&sibling, 100)?;
        old(root.path(), 100)?;
        let mut folders = Vec::new();
        for path in [root.path(), &sibling, &prefix_sibling, &unrelated, &inner] {
            let resolved = folder(&fs, path).await?;
            // The root holds no image, which is a held answer too.
            _ = cache.select(&resolved, WorkClass::Foreground).await;
            folders.push(resolved);
        }
        let held = cache.scan_count();
        assert_eq!(held, 5);

        // A change to a file in `album` touches `album` itself, and says nothing about the folders next to it or below it that it does not contain.
        cache.changed(&sibling.join("a.png"));
        for resolved in &folders {
            _ = cache.select(resolved, WorkClass::Foreground).await;
        }
        assert_eq!(cache.scan_count() - held, 1, "only the folder holding the changed file is selected again");

        let held = cache.scan_count();
        cache.changed(&sibling);
        for resolved in &folders {
            _ = cache.select(resolved, WorkClass::Foreground).await;
        }
        assert_eq!(
            cache.scan_count() - held,
            3,
            "a changed folder, its parent and what it contains are selected again, its prefix sibling and an unrelated folder are not"
        );
        Ok(())
    }

    #[tokio::test]
    async fn selection_invalidation_starts_a_lookup_of_its_own_after_the_change_test() -> TestResult {
        let root = tempfile::tempdir()?;
        let album = album(root.path(), "album")?;
        let (fs, budget) = service();
        let cache = Arc::new(RepresentativeSelection::new());
        let folder = folder(&fs, &album).await?;
        // Every stream permit is held, so the scan stops after it started and the lookup stays running.
        let mut permits = Vec::new();
        for _ in 0..12 {
            permits.push(budget.streams().ticket(WorkClass::Foreground).acquire().await?);
        }
        let first = {
            let (cache, folder) = (cache.clone(), folder.clone());
            tokio::spawn(async move { cache.select(&folder, WorkClass::Foreground).await })
        };
        while cache.scan_count() == 0 {
            tokio::task::yield_now().await;
        }

        cache.changed(&album.join("a.png"));
        // A request after the change does not join the lookup that began before it.
        let second = {
            let (cache, folder) = (cache.clone(), folder.clone());
            tokio::spawn(async move { cache.select(&folder, WorkClass::Foreground).await })
        };
        tokio::time::timeout(Duration::from_secs(10), async {
            while cache.scan_count() < 2 {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        permits.clear();
        first.await??;
        second.await??;

        let state = cache.state.lock();
        assert_eq!(state.entries.len(), 1, "the lookup that started after the change published");
        assert!(state.running.is_empty(), "both lookups left the registration when they ended");
        Ok(())
    }

    #[tokio::test]
    async fn selection_invalidation_forgets_one_target_for_the_candidate_retry_test() -> TestResult {
        let root = tempfile::tempdir()?;
        let (fs, _) = service();
        let cache = RepresentativeSelection::new();
        let first = folder(&fs, &album(root.path(), "first")?).await?;
        let second = folder(&fs, &album(root.path(), "second")?).await?;
        cache.select(&first, WorkClass::Foreground).await?;
        cache.select(&second, WorkClass::Foreground).await?;

        cache.forget_target(&first.path().to_nested_path_buf());
        cache.select(&first, WorkClass::Foreground).await?;
        cache.select(&second, WorkClass::Foreground).await?;
        assert_eq!(cache.scan_count(), 3, "the retry of one target leaves the other selections held");
        Ok(())
    }
}
