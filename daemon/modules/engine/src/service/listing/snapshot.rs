use std::{
    collections::{HashMap, HashSet},
    future::Future,
    sync::Arc,
    time::Duration,
};

use futures::{
    FutureExt as _,
    future::{BoxFuture, WeakShared},
};
use jiff::{SignedDuration, Timestamp};

use omnius_core_base::clock::Clock;

use crate::{
    core::nfs::driver::archive::ArchiveIdentity,
    service::storage::{NestedFsEntry, ResolvedStoragePath},
};
use crate::{
    prelude::*,
    service::listing::ListingConfig,
    service::{
        library::LibraryRelativePath,
        listing::{IndexConditions, IndexKey, ListOptions, ListSort, ListingEntries, SnapshotTimeline, SummaryIndex, TimelineOrder},
        timeline::TimelineIndex,
    },
};

type ScanFuture = BoxFuture<'static, std::result::Result<Arc<ListingSnapshot>, Arc<Error>>>;

/// 変更した Entry と、その祖先を Library ごとに重複なく持つ。
#[derive(Default, Clone)]
pub struct ListingInvalidation {
    ancestors: HashMap<String, HashSet<String>>,
    entries: HashMap<String, HashSet<String>>,
    /// Libraries whose every listing is affected, because a change covered their root.
    whole: HashSet<String>,
}

impl ListingInvalidation {
    pub fn include_entry(&mut self, library: &str, path: &str) -> Result<()> {
        let relative = LibraryRelativePath::parse(path)?;
        let ancestors = self.ancestors.entry(library.to_string()).or_default();
        for end in 0..relative.segments().len() {
            ancestors.insert(format!("/{}", relative.segments()[..end].join("/")));
        }
        self.entries.entry(library.to_string()).or_default().insert(format!("/{}", relative.segments().join("/")));
        Ok(())
    }

    /// Affects every listing of `library`, for a change that covered its root.
    pub fn include_library(&mut self, library: &str) {
        self.whole.insert(library.to_string());
        self.entries.entry(library.to_string()).or_default().insert("/".to_string());
    }

    /// 変更した Entry の Library 相対パスを Library ごとに返す。
    pub fn entries(&self) -> HashMap<String, Vec<String>> {
        self.entries.iter().map(|(library, paths)| (library.clone(), paths.iter().cloned().collect())).collect()
    }

    pub fn affects(&self, library: &str, path: &str) -> bool {
        self.whole.contains(library) || self.ancestors.get(library).is_some_and(|paths| paths.contains(path))
    }

    fn matches(&self, key: &SnapshotKey) -> bool {
        self.affects(&key.library, &key.path)
    }
}

/// 対象と、走査範囲を決める指定。並べ方と名前の条件は含めない。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SnapshotKey {
    library: String,
    path: String,
    recursive: bool,
    include_hidden: bool,
    /// Whether the Scope reads the insides of archives, since a walk and an answer from the name index hold different Entries for the same location.
    inside_archives: bool,
    /// The exclusion patterns that apply to the location, which the listing leaves out, so that a Scope without them shares the snapshot of folder view.
    excludes: Vec<String>,
    /// Set for a listing answered from the name index, which holds only the matches of these conditions.
    conditions: Option<IndexKey>,
}

impl SnapshotKey {
    pub fn new(library: &str, path: &str, options: &ListOptions) -> Result<Self> {
        let relative = LibraryRelativePath::parse(path)?;
        Ok(Self {
            library: library.to_string(),
            path: format!("/{}", relative.segments().join("/")),
            recursive: options.recursive(),
            include_hidden: options.include_hidden(),
            inside_archives: options.inside_archives(),
            excludes: options.excludes().raw().to_vec(),
            conditions: None,
        })
    }

    /// The key of a listing answered from the name index for `conditions`.
    pub fn answered_from(mut self, conditions: &IndexConditions) -> Self {
        self.conditions = Some(conditions.key());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotVersion {
    Local(Option<Timestamp>),
    Archive(ArchiveIdentity),
}

impl SnapshotVersion {
    pub fn for_folder(folder: &ResolvedStoragePath, entry: &NestedFsEntry, recursive: bool) -> Option<Self> {
        if recursive {
            return None;
        }
        Some(match folder.archive_identity() {
            Some(identity) => Self::Archive(identity),
            None => Self::Local(entry.meta.modified),
        })
    }

    fn needs_next_refresh(&self, started_at: Timestamp) -> bool {
        matches!(self, Self::Local(Some(modified)) if started_at - *modified < SignedDuration::from_secs(2))
    }
}

/// 1 回の走査の Entry と、要求された並べ方ごとの索引。
pub struct ListingSnapshot {
    id: String,
    entries: ListingEntries,
    version: Option<SnapshotVersion>,
    created_at: Timestamp,
    refresh_next: bool,
    orders: Mutex<HashMap<ListSort, Arc<Vec<usize>>>>,
    /// The order of the matching Entries in timeline-date order, built at the first request for it. One is kept, and a request with another key replaces it.
    timeline: TokioMutex<Option<Arc<TimelineOrder>>>,
}

impl ListingSnapshot {
    /// 条件に合う Entry の位置を、並べ方の順で返す。
    pub fn matching(&self, options: &ListOptions) -> Vec<usize> {
        options.matching(&self.entries, &self.order(options.sort()))
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn entries(&self) -> &ListingEntries {
        &self.entries
    }

    /// The timeline-date order of the Entries that match `options`, as the rows of `index` date them, built when it is first asked for and kept while the key of `options`
    /// stays the same. An Entry without a row, which is not an image or video or has not been aggregated yet, is left out. `library` is the Library of the snapshot's location.
    pub async fn timeline(self: &Arc<Self>, library: &str, options: &ListOptions, index: &TimelineIndex) -> Result<SnapshotTimeline> {
        let key = options.timeline_key(self.entries.read_archives);
        let mut kept = self.timeline.lock().await;
        if let Some(order) = kept.as_ref().filter(|order| order.is_for(library, &key)) {
            return Ok(SnapshotTimeline::new(self.clone(), order.clone()));
        }
        let order = Arc::new(TimelineOrder::build(&self.entries, &self.matching(options), library, key, index).await?);
        *kept = Some(order.clone());
        Ok(SnapshotTimeline::new(self.clone(), order))
    }

    fn order(&self, sort: ListSort) -> Arc<Vec<usize>> {
        self.orders.lock().entry(sort).or_insert_with(|| Arc::new(sort.indices(&self.entries))).clone()
    }

    fn fresh(&self, version: &Option<SnapshotVersion>, now: Timestamp, max_age: Duration) -> bool {
        !self.refresh_next && self.version == *version && now - self.created_at < SignedDuration::try_from(max_age).unwrap_or(SignedDuration::MAX)
    }
}

struct CachedSnapshot {
    snapshot: Arc<ListingSnapshot>,
    last_used: Timestamp,
}

struct ScanFlight {
    id: String,
    version: Option<SnapshotVersion>,
    future: WeakShared<ScanFuture>,
}

#[derive(Default)]
struct SnapshotStore {
    cached: HashMap<SnapshotKey, CachedSnapshot>,
    flights: HashMap<SnapshotKey, ScanFlight>,
}

impl SnapshotStore {
    fn prune(&mut self, now: Timestamp, config: &ListingConfig) {
        self.cached.retain(|_, cached| {
            now - cached.last_used < SignedDuration::from_secs(config.snapshot_idle_secs as i64)
                && now - cached.snapshot.created_at < SignedDuration::from_secs(config.snapshot_max_age_secs as i64)
        });
        self.flights.retain(|_, flight| flight.future.upgrade().is_some());
    }

    fn insert(&mut self, key: SnapshotKey, snapshot: Arc<ListingSnapshot>, now: Timestamp, capacity: usize) {
        if snapshot.entries.len() > capacity {
            return;
        }
        let mut count: usize = self.cached.values().map(|cached| cached.snapshot.entries.len()).sum();
        while count > capacity - snapshot.entries.len() {
            let Some(oldest) = self.cached.iter().min_by_key(|(_, cached)| cached.last_used).map(|(key, _)| key.clone()) else {
                break;
            };
            count -= self.cached.remove(&oldest).unwrap().snapshot.entries.len();
        }
        self.cached.insert(key, CachedSnapshot { snapshot, last_used: now });
    }
}

/// 完成済みの一覧と、要求が共有する走査を所有する。
pub struct ListingSnapshots {
    child_probes: Arc<crate::service::library::ChildProbeCache>,
    config: ListingConfig,
    clock: Arc<dyn Clock + Send + Sync>,
    store: Mutex<SnapshotStore>,
    summaries: Arc<SummaryIndex>,
}

impl ListingSnapshots {
    pub fn child_probes(&self) -> &Arc<crate::service::library::ChildProbeCache> {
        &self.child_probes
    }

    pub async fn invalidate(&self, invalidation: &ListingInvalidation) {
        {
            let mut store = self.store.lock();
            store.cached.retain(|key, _| !invalidation.matches(key));
            store.flights.retain(|key, _| !invalidation.matches(key));
        }
        self.child_probes.invalidate(invalidation);
        self.summaries.invalidate(invalidation).await;
    }

    pub async fn open(config: ListingConfig, clock: Arc<dyn Clock + Send + Sync>, dir: &std::path::Path, io_pools: Arc<crate::core::work::IoPools>) -> Arc<Self> {
        let summaries = SummaryIndex::open(config.clone(), clock.clone(), dir, io_pools).await;
        Self::from_parts(config, clock, summaries)
    }

    fn from_parts(config: ListingConfig, clock: Arc<dyn Clock + Send + Sync>, summaries: Arc<SummaryIndex>) -> Arc<Self> {
        let interval_secs = config.snapshot_idle_secs.min(config.snapshot_max_age_secs).clamp(1, 60);
        let snapshots = Arc::new(Self {
            child_probes: Arc::new(Default::default()),
            summaries,
            config,
            clock,
            store: Mutex::new(SnapshotStore::default()),
        });
        let weak = Arc::downgrade(&snapshots);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(interval_secs));
            loop {
                interval.tick().await;
                let Some(snapshots) = weak.upgrade() else {
                    break;
                };
                snapshots.store.lock().prune(snapshots.clock.now(), &snapshots.config);
            }
        });
        snapshots
    }

    pub fn summaries(&self) -> Arc<SummaryIndex> {
        self.summaries.clone()
    }

    pub fn recursive_max_entries(&self) -> usize {
        self.config.recursive_max_entries
    }

    pub async fn get_or_scan<F, Fut>(self: &Arc<Self>, key: SnapshotKey, version: Option<SnapshotVersion>, scan: F) -> Result<Arc<ListingSnapshot>>
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = Result<ListingEntries>> + Send + 'static,
    {
        let future = {
            let now = self.clock.now();
            let mut store = self.store.lock();
            store.prune(now, &self.config);
            if let Some(cached) = store.cached.get_mut(&key)
                && cached.snapshot.fresh(&version, now, Duration::from_secs(self.config.snapshot_max_age_secs))
            {
                cached.last_used = now;
                return Ok(cached.snapshot.clone());
            }
            store.cached.remove(&key);
            let existing = store
                .flights
                .get(&key)
                .filter(|flight| flight.version == version)
                .and_then(|flight| flight.future.upgrade());
            match existing {
                Some(future) => future,
                None => {
                    let owner = self.clone();
                    let flight_id = uuid::Uuid::new_v4().to_string();
                    let id = flight_id.clone();
                    let scan_key = key.clone();
                    let scan_version = version.clone();
                    let future: ScanFuture = async move {
                        let entries = scan().await.map_err(Arc::new)?;
                        let created_at = owner.clock.now();
                        let snapshot = Arc::new(ListingSnapshot {
                            id,
                            entries,
                            refresh_next: scan_version.as_ref().is_some_and(|version| version.needs_next_refresh(now)),
                            version: scan_version,
                            created_at,
                            orders: Mutex::new(HashMap::new()),
                            timeline: TokioMutex::new(None),
                        });
                        let mut store = owner.store.lock();
                        // 破棄や版の変更で別の走査が始まった場合、古い走査の結果は保持しない。
                        if store.flights.get(&scan_key).is_some_and(|flight| flight.id == snapshot.id) {
                            store.flights.remove(&scan_key);
                            store.prune(created_at, &owner.config);
                            store.insert(scan_key, snapshot.clone(), created_at, owner.config.snapshot_capacity_entries);
                        }
                        Ok(snapshot)
                    }
                    .boxed();
                    let future = future.shared();
                    // 集合は弱参照だけを持つ。待つ要求がすべて消えれば走査も Drop される。
                    store.flights.insert(
                        key,
                        ScanFlight {
                            id: flight_id,
                            version,
                            future: future.downgrade().unwrap(),
                        },
                    );
                    future
                }
            }
        };
        future.await.map_err(|error| Error::from_error(error.clone(), error.kind().clone()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use futures::poll;
    use testresult::TestResult;

    use omnius_core_base::clock::FakeClockUtc;

    use crate::service::listing::test_support::{Conditions, clock, entry, invalidation, scope, snapshots, walked};

    use super::*;

    fn key(path: &str) -> SnapshotKey {
        SnapshotKey::new("test", path, &Conditions::default().options()).unwrap()
    }

    fn entries(count: usize) -> ListingEntries {
        walked((0..count).map(|index| entry(&format!("{index}.txt"))).collect())
    }

    async fn get(snapshots: &Arc<ListingSnapshots>, path: &str, count: usize) -> Arc<ListingSnapshot> {
        snapshots.get_or_scan(key(path), None, move || async move { Ok(entries(count)) }).await.unwrap()
    }

    #[test]
    fn snapshot_keys_differ_by_the_insides_of_archives() -> TestResult {
        let key = |recursive, inside_archives| {
            let conditions = Conditions {
                recursive,
                inside_archives,
                ..Default::default()
            };
            SnapshotKey::new("test", "/", &conditions.options())
        };
        assert_ne!(key(true, false)?, key(true, true)?);
        assert_eq!(key(true, true)?, key(true, true)?);
        assert_eq!(key(false, false)?, key(false, true)?, "the insides change nothing in a listing of direct children");
        let ordered = Conditions {
            query: Some("a"),
            sort: Some("size"),
            offset: 2,
            ..Default::default()
        };
        assert_eq!(
            SnapshotKey::new("test", "/", &ordered.options())?,
            self::key("/"),
            "every order, name condition, and page is cut from one snapshot"
        );
        let answered = |kinds| {
            let options = Conditions {
                recursive: true,
                inside_archives: true,
                kinds,
                ..Default::default()
            }
            .options();
            let conditions = options.index_conditions().expect("a recursive listing that reads the insides is answered from the index");
            SnapshotKey::new("test", "/", &options).map(|key| key.answered_from(&conditions))
        };
        assert_ne!(answered(&[])?, answered(&["image"])?);
        assert_eq!(answered(&["image"])?, answered(&["image"])?);
        assert_ne!(answered(&[])?, key(true, true)?, "an answer from the index does not share the walk's snapshot");
        Ok(())
    }

    #[tokio::test]
    async fn a_change_outside_the_program_rebuilds_the_snapshot() -> TestResult {
        let clock = Arc::new(FakeClockUtc::new(Timestamp::now() + SignedDuration::from_secs(10)));
        let (_dir, state) = crate::service::library::mutation::tests::state_with_clock(Default::default(), clock).await?;
        let root = &state.conf.libraries[0].path;
        let scope = scope(&["test"], false, false);
        let list = || async { state.library.list_entries(&scope, &HashMap::new(), &Conditions::default().options()).await };
        let first = list().await?;
        let modified = std::fs::metadata(root)?.modified()?;
        std::fs::write(root.join("new.txt"), b"new")?;
        // The version changes whatever the precision of the modification time is.
        std::fs::set_times(root, std::fs::FileTimes::new().set_modified(modified + Duration::from_secs(3)))?;
        let second = list().await?;
        assert_ne!(first.snapshot, second.snapshot);
        assert_eq!(second.entries[0].entry.name, "new.txt");
        assert_eq!(second.snapshot, list().await?.snapshot);
        Ok(())
    }

    #[tokio::test]
    async fn capacity_evicts_least_recently_used() {
        let clock = clock();
        let config = ListingConfig {
            snapshot_capacity_entries: 5,
            recursive_max_entries: 2,
            ..Default::default()
        };
        let (_dir, snapshots) = snapshots(config, clock.clone()).await;
        let a = get(&snapshots, "/a", 2).await;
        clock.advance(Duration::from_secs(1));
        let b = get(&snapshots, "/b", 2).await;
        clock.advance(Duration::from_secs(1));
        assert_eq!(a.id, get(&snapshots, "/a", 2).await.id);
        clock.advance(Duration::from_secs(1));
        get(&snapshots, "/c", 2).await;
        assert!(snapshots.store.lock().cached.values().map(|cached| cached.snapshot.entries.len()).sum::<usize>() <= 5);
        assert_eq!(a.id, get(&snapshots, "/a", 2).await.id);
        assert_ne!(b.id, get(&snapshots, "/b", 2).await.id);
        let oversized = get(&snapshots, "/huge", 6).await;
        assert_eq!(oversized.entries.len(), 6);
        assert!(!snapshots.store.lock().cached.contains_key(&key("/huge")));
        assert_ne!(oversized.id, get(&snapshots, "/huge", 6).await.id);
    }

    #[tokio::test]
    async fn max_age_and_idle_expire() {
        let clock = clock();
        let (_dir, snapshots) = snapshots(
            ListingConfig {
                snapshot_max_age_secs: 5,
                snapshot_idle_secs: 3,
                ..Default::default()
            },
            clock.clone(),
        )
        .await;
        let first = get(&snapshots, "/", 1).await;
        clock.advance(Duration::from_secs(2));
        assert_eq!(first.id, get(&snapshots, "/", 1).await.id);
        clock.advance(Duration::from_secs(2));
        assert_eq!(first.id, get(&snapshots, "/", 1).await.id);
        clock.advance(Duration::from_secs(1));
        let aged = get(&snapshots, "/", 1).await;
        assert_ne!(first.id, aged.id);
        clock.advance(Duration::from_secs(3));
        assert_ne!(aged.id, get(&snapshots, "/", 1).await.id);
    }

    #[tokio::test]
    async fn recent_local_mtime_refreshes_next_request() -> TestResult {
        let clock = clock();
        let (_dir, snapshots) = snapshots(Default::default(), clock.clone()).await;
        let version = Some(SnapshotVersion::Local(Some(clock.now() - SignedDuration::from_secs(1))));
        let first = snapshots.get_or_scan(key("/"), version.clone(), || async { Ok(entries(1)) }).await?;
        let second = snapshots.get_or_scan(key("/"), version.clone(), || async { Ok(entries(1)) }).await?;
        assert_ne!(first.id, second.id);
        clock.advance(Duration::from_secs(1));
        let third = snapshots.get_or_scan(key("/"), version.clone(), || async { Ok(entries(1)) }).await?;
        let fourth = snapshots.get_or_scan(key("/"), version, || async { Ok(entries(1)) }).await?;
        assert_eq!(third.id, fourth.id);
        Ok(())
    }

    struct DropProbe(Arc<AtomicBool>);
    impl Drop for DropProbe {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    /// Concurrency: a walk that nobody waits for must not go on.
    #[tokio::test]
    async fn walk_stops_when_all_waiters_leave() {
        let (_dir, snapshots) = snapshots(Default::default(), clock()).await;
        let dropped = Arc::new(AtomicBool::new(false));
        let scanned = Arc::new(AtomicUsize::new(0));
        let stopped = dropped.clone();
        let calls = scanned.clone();
        let mut first = snapshots
            .get_or_scan(key("/"), None, move || async move {
                let _probe = DropProbe(stopped);
                calls.fetch_add(1, Ordering::SeqCst);
                futures::future::pending::<()>().await;
                Ok(entries(1))
            })
            .boxed();
        assert!(poll!(first.as_mut()).is_pending());
        let calls = scanned.clone();
        let mut second = snapshots
            .get_or_scan(key("/"), None, move || async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(entries(1))
            })
            .boxed();
        assert!(poll!(second.as_mut()).is_pending());
        assert_eq!(scanned.load(Ordering::SeqCst), 1);
        drop(first);
        assert!(!dropped.load(Ordering::SeqCst));
        drop(second);
        assert!(dropped.load(Ordering::SeqCst));
        let rebuilt = get(&snapshots, "/", 1).await;
        assert_eq!(rebuilt.entries.len(), 1);
    }

    /// Concurrency: requests for one folder at the same time.
    #[tokio::test]
    async fn simultaneous_requests_share_one_walk() -> TestResult {
        let (_dir, snapshots) = snapshots(Default::default(), clock()).await;
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let first = snapshots.get_or_scan(key("/"), None, move || async move {
            count.fetch_add(1, Ordering::SeqCst);
            tokio::task::yield_now().await;
            Ok(entries(2))
        });
        let count = calls.clone();
        let second = snapshots.get_or_scan(key("/"), None, move || async move {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(entries(2))
        });
        let (first, second) = tokio::join!(first, second);
        assert_eq!(first?.id, second?.id);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        Ok(())
    }

    #[tokio::test]
    async fn invalidation_removes_all_ancestor_variants() -> TestResult {
        let (_dir, snapshots) = snapshots(Default::default(), clock()).await;
        let mut invalidated = Vec::new();
        for path in ["/", "/a", "/a/b"] {
            for recursive in [false, true] {
                for hidden in [false, true] {
                    let conditions = Conditions {
                        recursive,
                        include_hidden: hidden,
                        ..Default::default()
                    };
                    let key = SnapshotKey::new("test", path, &conditions.options())?;
                    snapshots.get_or_scan(key.clone(), None, || async { Ok(entries(1)) }).await?;
                    invalidated.push(key);
                }
            }
        }
        let sibling = get(&snapshots, "/a-other", 1).await;
        let other_key = SnapshotKey::new("other", "/", &Conditions::default().options())?;
        let other = snapshots.get_or_scan(other_key.clone(), None, || async { Ok(entries(1)) }).await?;
        let changes = invalidation("test", "/a/x/../b/changed.txt");
        snapshots.invalidate(&changes).await;
        let store = snapshots.store.lock();
        assert!(invalidated.iter().all(|key| !store.cached.contains_key(key)));
        assert_eq!(store.cached[&key("/a-other")].snapshot.id, sibling.id);
        assert_eq!(store.cached[&other_key].snapshot.id, other.id);
        Ok(())
    }

    #[tokio::test]
    async fn mutation_observers_listing_discards_the_snapshots_of_every_view_when_an_operation_completes() -> TestResult {
        use crate::service::library::mutation::{ChangeEndpoint, LibraryChange, LibraryChangeObserver as _, LibraryView, observer::ListingObserver};

        let (_dir, snapshots) = snapshots(Default::default(), clock()).await;
        let mut discarded = Vec::new();
        for (library, path) in [("data", "/sub"), ("same", "/sub"), ("sub", "/"), ("data", "/")] {
            let key = SnapshotKey::new(library, path, &Conditions::default().options())?;
            snapshots.get_or_scan(key.clone(), None, || async { Ok(entries(1)) }).await?;
            discarded.push(key);
        }
        let unrelated = SnapshotKey::new("other", "/", &Conditions::default().options())?;
        let sibling = SnapshotKey::new("data", "/sub-other", &Conditions::default().options())?;
        for key in [&unrelated, &sibling] {
            snapshots.get_or_scan(key.clone(), None, || async { Ok(entries(1)) }).await?;
        }

        let view = |library: &str, path: &str| LibraryView {
            library: library.to_string(),
            path: path.to_string(),
        };
        let deleted = LibraryChange::FileDeleted(ChangeEndpoint {
            path: std::path::PathBuf::from("/srv/data/sub/a.jpg"),
            views: vec![view("data", "/sub/a.jpg"), view("same", "/sub/a.jpg"), view("sub", "/a.jpg")],
        });
        let mut observer = ListingObserver::new(snapshots.clone());
        let mut state = ListingInvalidation::default();

        observer.on_change(&mut state, &deleted).await;
        assert!(
            discarded.iter().all(|key| snapshots.store.lock().cached.contains_key(key)),
            "nothing is discarded before the operation completes"
        );

        observer.on_complete(state).await;
        let store = snapshots.store.lock();
        assert!(
            discarded.iter().all(|key| !store.cached.contains_key(key)),
            "every view and ancestor of the change is discarded"
        );
        assert!(
            store.cached.contains_key(&unrelated) && store.cached.contains_key(&sibling),
            "an unrelated Library and a prefix sibling stay"
        );
        Ok(())
    }

    /// Concurrency: a walk that began before a change must not bring the old listing back.
    #[tokio::test]
    async fn invalidated_walk_cannot_restore_old_snapshot() -> TestResult {
        let (_dir, snapshots) = snapshots(Default::default(), clock()).await;
        let (send, receive) = futures::channel::oneshot::channel();
        let mut old = snapshots
            .get_or_scan(key("/"), None, move || async move {
                receive.await.unwrap();
                Ok(entries(1))
            })
            .boxed();
        assert!(poll!(old.as_mut()).is_pending());
        snapshots.invalidate(&invalidation("test", "/changed.txt")).await;
        let new = get(&snapshots, "/", 2).await;
        send.send(()).unwrap();
        assert_ne!(old.await?.id, new.id);
        assert_eq!(get(&snapshots, "/", 2).await.id, new.id);
        Ok(())
    }
}
