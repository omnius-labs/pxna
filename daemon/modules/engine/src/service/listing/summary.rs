use crate::model::{EntrySummary, EntryType};
use crate::service::listing::{ListRequest, PageKind};
use std::{
    collections::HashMap,
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use crate::{
    perf_span,
    service::{ResolvedStoragePath, WorkBudget, WorkClass},
};
use futures::{
    FutureExt as _, StreamExt as _,
    future::{BoxFuture, WeakShared},
};
use jiff::{SignedDuration, Timestamp};
use omnius_core_base::clock::Clock;
use serde::{Deserialize, Serialize};

use super::ExcludePatterns;
use tracing::{Instrument as _, Span, field::Empty};

use super::{
    EntryKinds, EntryPosition, ListOptions, ListSort, ListSortKey, ListingInvalidation, MarkFilter, MarkSelection, NameFilter, Scope, SnapshotVersion, SortValue, SummaryPage,
    SummaryQuery,
};
use crate::{
    prelude::*,
    service::{
        library::{EntryConverter, LibraryConfig, LibraryRelativePath},
        listing::ListingConfig,
    },
};

mod persistence;
use persistence::SummaryPersistence;

type SummaryFuture = BoxFuture<'static, std::result::Result<Arc<SummarySnapshot>, Arc<Error>>>;

/// 軽量一覧の条件。metadata が必要な並びを受け入れない。
pub struct SummaryOptions(ListOptions, bool);

impl SummaryOptions {
    /// The summary that `listEntries` returns with `fields` of `summary`: the direct children of its one location, in name or kind order, through a name
    /// condition and, for the tree, the kinds of folders and archives. Anything else is `InvalidInput`.
    pub fn from_entries(request: &ListRequest, libraries: &[LibraryConfig]) -> Result<Self> {
        let invalid = |message: &str| Error::new(ErrorKind::InvalidInput).with_message(message.to_string());
        let [_] = request.scope.locations.as_slice() else {
            return Err(invalid("a summary lists one location"));
        };
        if request.scope.recursive.unwrap_or(false) {
            return Err(invalid("a summary lists the direct children of its location"));
        }
        let filter = request.filter.as_ref();
        if filter.is_some_and(|filter| filter.rating.is_some() || filter.tags.as_ref().is_some_and(|tags| !tags.is_empty())) {
            return Err(invalid("a summary takes no rating or tag condition"));
        }
        let kinds = filter.and_then(|filter| filter.kinds.clone()).unwrap_or_default();
        let folders_only = match kinds.as_slice() {
            [] => false,
            [a, b] if (a == "folder" && b == "archive") || (a == "archive" && b == "folder") => true,
            _ => return Err(invalid("a summary takes no kinds, or folders and archives")),
        };
        let page = request.page.as_ref();
        if page.is_some_and(|page| matches!(page.kind, PageKind::Cursor)) {
            return Err(invalid("a summary is an offset page"));
        }
        let options = request.options.as_ref();
        let mut summary = Self::from_query(&SummaryQuery {
            offset: page.and_then(|page| page.offset),
            query: filter.and_then(|filter| filter.query.clone()),
            limit: page.and_then(|page| page.limit),
            sort: request.sort.clone(),
            order: request.order.clone(),
            include_hidden: options.and_then(|options| options.include_hidden),
            folders_first: options.and_then(|options| options.folders_first),
            folders_only: Some(folders_only),
        })?;
        // The summary is a listing of the one location, so its exclusion patterns are checked and applied like any other.
        let scope = Scope::from_request(&request.scope, libraries)?;
        let location = scope
            .locations()
            .first()
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_message("a summary lists one location"))?;
        summary.0.excludes = scope.excludes_for(location.library_id())?;
        summary.1 = scope.is_excluded(location.library_id(), location.path().segments());
        Ok(summary)
    }

    pub fn from_query(query: &SummaryQuery) -> Result<Self> {
        let sort = ListSort::parse(query.sort.as_deref(), query.order.as_deref(), query.folders_first.unwrap_or(false))?;
        if !matches!(sort.key, ListSortKey::Name | ListSortKey::Kind) {
            return Err(Error::new(ErrorKind::InvalidInput).with_message("summary sort must be name or kind"));
        }
        Ok(Self(
            ListOptions {
                recursive: false,
                include_hidden: query.include_hidden.unwrap_or(false),
                folders_only: query.folders_only.unwrap_or(false),
                sort,
                filter: NameFilter::new(query.query.as_deref().unwrap_or_default()),
                marks: MarkFilter::default(),
                selection: MarkSelection::default(),
                kinds: EntryKinds::default(),
                inside_archives: false,
                timeline: false,
                excludes: ExcludePatterns::default(),
                offset: query.offset.unwrap_or(0),
                limit: ListOptions::parse_limit(query.limit)?,
            },
            false,
        ))
    }

    pub fn include_hidden(&self) -> bool {
        self.0.include_hidden
    }

    pub fn location_excluded(&self) -> bool {
        self.1
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SummaryKey {
    library: String,
    root: PathBuf,
    path: String,
    include_hidden: bool,
}

impl SummaryKey {
    pub fn library(&self) -> &str {
        &self.library
    }

    pub fn new(library: &str, root: &Path, path: &str, options: &SummaryOptions) -> Result<Self> {
        Self::for_probe(library, root, path, options.include_hidden())
    }
    pub fn for_probe(library: &str, root: &Path, path: &str, include_hidden: bool) -> Result<Self> {
        let relative = LibraryRelativePath::parse(path)?;
        Ok(Self {
            library: library.to_string(),
            root: root.to_path_buf(),
            path: format!("/{}", relative.segments().join("/")),
            include_hidden,
        })
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct SummaryEntry {
    entry: EntrySummary,
    normalized: String,
}

/// 一度だけ整列した軽量な列。詳細の到着では位置も id も変えない。
#[derive(Clone, Serialize, Deserialize)]
pub struct SummaryData {
    entries: Vec<SummaryEntry>,
    name_order: Vec<usize>,
    kind_order: Vec<usize>,
    folder_count: u64,
}

impl SummaryData {
    pub async fn scan(folder: &ResolvedStoragePath, root: &Path, include_hidden: bool, budget: &WorkBudget) -> Result<Self> {
        let span = perf_span!("summary_scan", entry_count = Empty);
        Self::scan_traced(folder, root, include_hidden, budget).instrument(span).await
    }

    async fn scan_traced(folder: &ResolvedStoragePath, root: &Path, include_hidden: bool, budget: &WorkBudget) -> Result<Self> {
        let mut stream = folder.find_entry_summaries(WorkClass::Foreground).await?;
        let converter = EntryConverter::new(root);
        let mut entries = Vec::new();
        while let Some(entry) = stream.next().await {
            let entry = converter.convert_summary(&entry?)?;
            if !include_hidden && entry.name.starts_with('.') {
                continue;
            }
            entries.push(SummaryEntry {
                normalized: NameFilter::normalize(&entry.name),
                entry,
            });
        }
        let data = budget
            .io()
            .ticket(WorkClass::Foreground)
            .acquire()
            .await?
            .run_blocking(move || Self::new(entries))
            .await
            .map_err(|error| error.with_message("cannot sort summary"))?;
        Span::current().record("entry_count", data.entries.len());
        Ok(data)
    }

    fn new(entries: Vec<SummaryEntry>) -> Self {
        let order = |sort_key| {
            let sort = ListSort {
                key: sort_key,
                descending: false,
                folders_first: false,
            };
            let positions: Vec<_> = entries.iter().map(|listed| Self::position(&listed.entry, sort_key)).collect();
            let mut indices: Vec<_> = (0..entries.len()).collect();
            indices.sort_by(|&a, &b| sort.compare(&positions[a], &positions[b]));
            indices
        };
        let name_order = order(ListSortKey::Name);
        let kind_order = order(ListSortKey::Kind);
        let folder_count = entries.iter().filter(|entry| Self::folder_like(&entry.entry)).count() as u64;
        Self {
            entries,
            name_order,
            kind_order,
            folder_count,
        }
    }

    fn valid_for(&self, key: &SummaryKey) -> bool {
        let mut paths = std::collections::HashSet::new();
        for listed in &self.entries {
            let entry = &listed.entry;
            let Ok(path) = LibraryRelativePath::parse(&entry.path) else {
                return false;
            };
            let segments = path.segments();
            if segments.is_empty()
                || format!("/{}", segments.join("/")) != entry.path
                || format!("/{}", segments[..segments.len() - 1].join("/")) != key.path
                || segments.last() != Some(&entry.name)
                || !paths.insert(&entry.path)
                || (!key.include_hidden && entry.name.starts_with('.'))
                || (entry.archive && entry.kind != EntryType::File)
                || listed.normalized != NameFilter::normalize(&entry.name)
            {
                return false;
            }
        }
        if self.folder_count != self.entries.iter().filter(|entry| Self::folder_like(&entry.entry)).count() as u64 {
            return false;
        }
        for (order, key) in [(&self.name_order, ListSortKey::Name), (&self.kind_order, ListSortKey::Kind)] {
            if order.len() != self.entries.len() {
                return false;
            }
            let mut seen = vec![false; self.entries.len()];
            for &index in order {
                if index >= seen.len() || std::mem::replace(&mut seen[index], true) {
                    return false;
                }
            }
            let sort = ListSort {
                key,
                descending: false,
                folders_first: false,
            };
            if order.windows(2).any(|pair| {
                sort.compare(&Self::position(&self.entries[pair[0]].entry, key), &Self::position(&self.entries[pair[1]].entry, key))
                    .is_gt()
            }) {
                return false;
            }
        }
        true
    }

    fn folder_like(entry: &EntrySummary) -> bool {
        entry.kind == EntryType::Folder || entry.archive
    }

    fn position(entry: &EntrySummary, key: ListSortKey) -> EntryPosition {
        EntryPosition {
            folder_like: Self::folder_like(entry),
            path: entry.path.clone(),
            key: if key == ListSortKey::Kind {
                SortValue::Kind(ListSort::kind_rank(&entry.kind))
            } else {
                SortValue::Name(entry.name.clone())
            },
        }
    }

    /// Returns the positions that pass the conditions, in the order the page is cut from.
    fn matching(&self, options: &ListOptions) -> Vec<usize> {
        let base = if options.sort.key == ListSortKey::Name { &self.name_order } else { &self.kind_order };
        let groups = if options.sort.folders_first { vec![Some(true), Some(false)] } else { vec![None] };
        let mut matching = Vec::new();
        for group in groups {
            let indices: Box<dyn Iterator<Item = &usize>> = if options.sort.descending { Box::new(base.iter().rev()) } else { Box::new(base.iter()) };
            for &index in indices {
                let listed = &self.entries[index];
                let folder = Self::folder_like(&listed.entry);
                if options.excludes.is_excluded(&listed.entry.path)
                    || group.is_some_and(|expected| folder != expected)
                    || (options.folders_only && !folder)
                    || !options.filter.matches(&listed.normalized)
                {
                    continue;
                }
                matching.push(index);
            }
        }
        matching
    }

    fn page(&self, options: &SummaryOptions, id: &str) -> SummaryPage {
        let options = &options.0;
        let matching = self.matching(options);
        let page = matching
            .iter()
            .skip(options.offset as usize)
            .take(options.limit)
            .map(|&index| self.entries[index].entry.clone())
            .collect();
        SummaryPage::new(page, matching.len() as u64, options.offset, id.to_string())
    }

    /// Finds the position of the Entry at `path` and cuts the page that holds it at a multiple of `limit`.
    fn locate(&self, options: &SummaryOptions, id: &str, path: &str) -> Option<SummaryPage> {
        let options = &options.0;
        let matching = self.matching(options);
        let position = matching.iter().position(|&index| self.entries[index].entry.path == path)? as u64;
        let limit = options.limit as u64;
        let offset = position / limit * limit;
        let page = matching
            .iter()
            .skip(offset as usize)
            .take(options.limit)
            .map(|&index| self.entries[index].entry.clone())
            .collect();
        Some(SummaryPage::new(page, matching.len() as u64, offset, id.to_string()))
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SummarySnapshot {
    schema: u32,
    id: String,
    key: SummaryKey,
    version: Option<String>,
    created_at: Timestamp,
    data: SummaryData,
}

impl SummarySnapshot {
    pub fn page(&self, options: &SummaryOptions) -> SummaryPage {
        self.data.page(options, &self.id)
    }

    pub fn locate(&self, options: &SummaryOptions, path: &str) -> Option<SummaryPage> {
        self.data.locate(options, &self.id, path)
    }

    fn fresh(&self, version: &Option<String>, now: Timestamp, config: &ListingConfig) -> bool {
        version.is_some() && &self.version == version && now >= self.created_at && now - self.created_at < SignedDuration::from_secs(config.snapshot_max_age_secs as i64)
    }
}

struct CachedSummary {
    snapshot: Arc<SummarySnapshot>,
    used: Timestamp,
}
struct SummaryFlight {
    id: String,
    version: Option<String>,
    future: WeakShared<SummaryFuture>,
}
#[derive(Default)]
struct SummaryStore {
    cached: HashMap<SummaryKey, CachedSummary>,
    flights: HashMap<SummaryKey, SummaryFlight>,
}

impl SummaryStore {
    fn prune(&mut self, now: Timestamp, config: &ListingConfig) {
        self.cached
            .retain(|_, value| value.snapshot.fresh(&value.snapshot.version, now, config) && now - value.used < SignedDuration::from_secs(config.snapshot_idle_secs as i64));
        self.flights.retain(|_, value| value.future.upgrade().is_some());
    }

    fn insert(&mut self, snapshot: Arc<SummarySnapshot>, now: Timestamp, capacity: usize) {
        let len = snapshot.data.entries.len().max(1);
        if len > capacity || snapshot.version.is_none() {
            return;
        }
        let mut total: usize = self.cached.values().map(|cached| cached.snapshot.data.entries.len().max(1)).sum();
        while total > capacity - len {
            let Some(key) = self.cached.iter().min_by_key(|(_, value)| value.used).map(|(key, _)| key.clone()) else {
                break;
            };
            total -= self.cached.remove(&key).unwrap().snapshot.data.entries.len().max(1);
        }
        self.cached.insert(snapshot.key.clone(), CachedSummary { snapshot, used: now });
    }
}

/// Library 単位の世代で、失効前に開始した保存の復活を防ぐ。
#[derive(Default)]
struct SummaryEpochs(Mutex<HashMap<String, u64>>);
impl SummaryEpochs {
    fn current(&self, library: &str) -> u64 {
        *self.0.lock().get(library).unwrap_or(&0)
    }
    fn advance(&self, invalidation: &ListingInvalidation) {
        let mut epochs = self.0.lock();
        for library in invalidation.entries().keys() {
            let value = epochs.entry(library.clone()).or_default();
            *value = value.wrapping_add(1);
        }
    }
}

/// 同一の軽量一覧を要求間で共有する。詳細一覧の metadata を仮値へ置き換えない。
pub struct SummaryIndex {
    config: ListingConfig,
    clock: Arc<dyn Clock + Send + Sync>,
    store: Mutex<SummaryStore>,
    persistence: Option<SummaryPersistence>,
    epochs: Arc<SummaryEpochs>,
}

impl SummaryIndex {
    pub async fn open(config: ListingConfig, clock: Arc<dyn Clock + Send + Sync>, dir: &Path, budget: Arc<WorkBudget>) -> Arc<Self> {
        let epochs = Arc::new(SummaryEpochs::default());
        let persistence = SummaryPersistence::open(dir, config.clone(), clock.clone(), epochs.clone(), budget).await;
        Self::from_parts(config, clock, persistence, epochs)
    }

    fn from_parts(config: ListingConfig, clock: Arc<dyn Clock + Send + Sync>, persistence: Option<SummaryPersistence>, epochs: Arc<SummaryEpochs>) -> Arc<Self> {
        let interval_secs = config.snapshot_idle_secs.min(config.snapshot_max_age_secs).clamp(1, 60);
        let index = Arc::new(Self {
            config,
            clock,
            store: Mutex::new(SummaryStore::default()),
            persistence,
            epochs,
        });
        let weak = Arc::downgrade(&index);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(interval_secs));
            loop {
                interval.tick().await;
                let Some(index) = weak.upgrade() else {
                    break;
                };
                index.store.lock().prune(index.clock.now(), &index.config);
            }
        });
        index
    }

    pub async fn invalidate(&self, invalidation: &ListingInvalidation) {
        self.epochs.advance(invalidation);
        {
            let mut store = self.store.lock();
            store.cached.retain(|key, _| !invalidation.affects(&key.library, &key.path));
            store.flights.retain(|key, _| !invalidation.affects(&key.library, &key.path));
        }
        if let Some(persistence) = &self.persistence {
            persistence.invalidate(invalidation).await;
        }
    }

    fn version(version: &Option<SnapshotVersion>, now: Timestamp) -> Option<String> {
        match version {
            Some(SnapshotVersion::Local(Some(modified))) if now - *modified >= SignedDuration::from_secs(2) => {
                Some(format!("local:{}:{}", modified.as_second(), modified.subsec_nanosecond()))
            }
            Some(SnapshotVersion::Archive(identity)) => Some(format!("archive:{}", identity.to_hex())),
            _ => None,
        }
    }

    pub fn cached_folder_children(&self, key: &SummaryKey, version: Option<SnapshotVersion>) -> Option<bool> {
        let now = self.clock.now();
        let version = Self::version(&version, now);
        let store = self.store.lock();
        let cached = store.cached.get(key)?;
        cached.snapshot.fresh(&version, now, &self.config).then_some(cached.snapshot.data.folder_count > 0)
    }

    pub async fn get_or_scan<F, Fut>(self: &Arc<Self>, key: SummaryKey, version: Option<SnapshotVersion>, scan: F) -> Result<Arc<SummarySnapshot>>
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = Result<SummaryData>> + Send + 'static,
    {
        let future = {
            let now = self.clock.now();
            let version = Self::version(&version, now);
            let epoch = self.epochs.current(&key.library);
            let mut store = self.store.lock();
            store.prune(now, &self.config);
            if let Some(cached) = store.cached.get_mut(&key)
                && cached.snapshot.fresh(&version, now, &self.config)
            {
                cached.used = now;
                if let Some(persistence) = &self.persistence {
                    persistence.touch(key.clone(), epoch);
                }
                return Ok(cached.snapshot.clone());
            }
            store.cached.remove(&key);
            if let Some(future) = store.flights.get(&key).filter(|value| value.version == version).and_then(|value| value.future.upgrade()) {
                future
            } else {
                let owner = self.clone();
                let id = uuid::Uuid::new_v4().to_string();
                let flight_id = id.clone();
                let scan_key = key.clone();
                let scan_version = version.clone();
                let publish_id = flight_id.clone();
                let future: SummaryFuture = async move {
                    let loaded = if let Some(persistence) = &owner.persistence {
                        persistence.load(&scan_key, &scan_version, owner.clock.now()).await
                    } else {
                        None
                    };
                    let was_loaded = loaded.is_some();
                    let snapshot = if let Some(snapshot) = loaded {
                        Arc::new(snapshot)
                    } else {
                        let data = scan().await.map_err(Arc::new)?;
                        Arc::new(SummarySnapshot {
                            schema: 1,
                            id,
                            key: scan_key.clone(),
                            version: scan_version,
                            created_at: owner.clock.now(),
                            data,
                        })
                    };
                    let now = owner.clock.now();
                    let mut store = owner.store.lock();
                    if owner.epochs.current(&scan_key.library) == epoch && store.flights.get(&scan_key).is_some_and(|flight| flight.id == publish_id) {
                        store.flights.remove(&scan_key);
                        store.prune(now, &owner.config);
                        store.insert(snapshot.clone(), now, owner.config.snapshot_capacity_entries);
                        if let Some(persistence) = &owner.persistence {
                            if was_loaded {
                                persistence.touch(scan_key, epoch);
                            } else {
                                persistence.save(snapshot.clone(), epoch);
                            }
                        }
                    }
                    Ok(snapshot)
                }
                .boxed();
                let future = future.shared();
                store.flights.insert(
                    key,
                    SummaryFlight {
                        id: flight_id,
                        version,
                        future: future.downgrade().unwrap(),
                    },
                );
                future
            }
        };
        future.await.map_err(|error| Error::from_error(error.clone(), error.kind().clone()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use futures::poll;
    use omnius_core_base::clock::FakeClockUtc;
    use testresult::TestResult;

    use super::*;
    use crate::service::listing::test_support::{Conditions, invalidation, scope};

    fn options(value: serde_json::Value) -> SummaryOptions {
        SummaryOptions::from_query(&serde_json::from_value(value).unwrap()).unwrap()
    }

    /// An index that stores nothing.
    fn index(clock: Arc<FakeClockUtc>) -> Arc<SummaryIndex> {
        SummaryIndex::from_parts(Default::default(), clock, None, Arc::new(SummaryEpochs::default()))
    }

    fn data() -> SummaryData {
        SummaryData::new(vec![SummaryEntry {
            entry: EntrySummary::new("/a", "a", EntryType::File, false),
            normalized: "a".into(),
        }])
    }

    #[test]
    fn offset_in_response_summary_listing() -> TestResult {
        let entries = ["c", "a", "b"]
            .into_iter()
            .map(|name| SummaryEntry {
                entry: EntrySummary::new(format!("/{name}"), name, EntryType::File, false),
                normalized: name.into(),
            })
            .collect();
        let data = SummaryData::new(entries);
        assert_eq!(data.page(&options(serde_json::json!({"path": "/"})), "snapshot").offset, 0);
        assert_eq!(data.page(&options(serde_json::json!({"path": "/", "offset": 2, "limit": 2})), "snapshot").offset, 2);
        assert_eq!(data.page(&options(serde_json::json!({"path": "/", "offset": 50, "limit": 2})), "snapshot").offset, 50);
        Ok(())
    }

    fn summary_data(names: &[(&str, EntryType, bool)]) -> SummaryData {
        SummaryData::new(
            names
                .iter()
                .map(|(name, kind, archive)| SummaryEntry {
                    entry: EntrySummary::new(format!("/{name}"), *name, *kind, *archive),
                    normalized: (*name).into(),
                })
                .collect(),
        )
    }

    #[test]
    fn summary_options_take_the_scope_patterns_and_refuse_invalid_globs() -> TestResult {
        use crate::service::library::LibraryConfig;
        let libraries = [LibraryConfig {
            id: "test".to_string(),
            name: "Test".to_string(),
            path: PathBuf::from("/tmp"),
            readonly: false,
        }];
        let request = |pattern: &str| {
            let mut request = Conditions::default().request();
            request.scope.exclude_patterns = Some(vec![pattern.to_string()]);
            request
        };
        let options = SummaryOptions::from_entries(&request("**/cache/**"), &libraries)?;
        assert!(options.0.excludes.is_excluded("cache/a"));
        assert!(options.0.excludes.is_excluded("cache"));
        assert!(SummaryOptions::from_entries(&request("["), &libraries).is_err());
        Ok(())
    }

    #[test]
    fn summary_options_refuse_a_rating_or_tag_condition() {
        for (rating, tags) in [(Some("good"), &[][..]), (None, &["trip"][..])] {
            let request = Conditions {
                rating,
                tags,
                ..Default::default()
            }
            .request();
            let refused = SummaryOptions::from_entries(&request, &[]).err().map(|error| error.kind().clone());
            assert_eq!(refused, Some(ErrorKind::InvalidInput), "{rating:?} {tags:?}");
        }
    }

    #[test]
    fn summary_options_take_one_location_and_its_direct_children_only() {
        type Change<'a> = &'a dyn Fn(&mut ListRequest);
        let refused: [(&str, Change); 4] = [
            ("two locations", &|request| {
                let location = request.scope.locations[0].clone();
                request.scope.locations.push(location);
            }),
            ("recursion", &|request| request.scope.recursive = Some(true)),
            ("a kind other than folders and archives", &|request| {
                request.filter.as_mut().unwrap().kinds = Some(vec!["image".to_string()])
            }),
            ("a cursor page", &|request| request.page.as_mut().unwrap().kind = PageKind::Cursor),
        ];
        for (case, change) in refused {
            let mut request = Conditions::default().request();
            assert!(SummaryOptions::from_entries(&request, &[]).is_ok(), "{case}");
            change(&mut request);
            let error = SummaryOptions::from_entries(&request, &[]).map(|_| ()).unwrap_err();
            assert_eq!(*error.kind(), ErrorKind::InvalidInput, "{case}");
        }
    }

    #[test]
    fn summary_pages_leave_out_excluded_entries() -> TestResult {
        use EntryType::{File, Folder};
        let data = summary_data(&[("cache", Folder, false), ("a.txt", File, false), ("b.txt", File, false)]);
        let mut options = options(serde_json::json!({"path": "/", "limit": 2}));
        options.0.excludes = ExcludePatterns::parse(&["**/cache/**".to_string()])?;
        let page = data.page(&options, "snapshot");
        assert_eq!(page.total_count, 2);
        assert_eq!(page.entries.iter().map(|entry| entry.path.as_str()).collect::<Vec<_>>(), ["/a.txt", "/b.txt"]);
        assert!(data.locate(&options, "snapshot", "/cache").is_none());
        Ok(())
    }

    #[test]
    fn locate_summary_matches_the_page_of_the_same_offset() -> TestResult {
        use EntryType::{File, Folder};
        let data = summary_data(&[("b", Folder, false), ("c.txt", File, false), ("a.txt", File, false), ("d.zip", File, true)]);
        for sort in ["name", "kind"] {
            for order in ["asc", "desc"] {
                for folders_first in [false, true] {
                    for folders_only in [false, true] {
                        let value = |offset: u64| {
                            serde_json::json!({"path": "/", "sort": sort, "order": order, "foldersFirst": folders_first,
                                "foldersOnly": folders_only, "limit": 2, "offset": offset})
                        };
                        let current = options(value(0));
                        for &index in &data.matching(&current.0) {
                            let path = data.entries[index].entry.path.clone();
                            let found = data.locate(&current, "snapshot", &path).expect("a matching Entry has a position");
                            assert_eq!(found.offset % 2, 0);
                            assert_eq!(
                                found,
                                data.page(&options(value(found.offset)), "snapshot"),
                                "{sort} {order} first={folders_first} only={folders_only}"
                            );
                            assert!(found.entries.iter().any(|entry| entry.path == path));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn locate_summary_skips_entries_outside_the_sequence() -> TestResult {
        use EntryType::{File, Folder};
        let data = summary_data(&[("b", Folder, false), ("a.txt", File, false), ("c.zip", File, true)]);
        let hidden = summary_data(&[("b", Folder, false), ("a.txt", File, false)]);
        let base = options(serde_json::json!({"path": "/", "limit": 2}));
        assert!(data.locate(&base, "snapshot", "/b").is_some());
        assert!(data.locate(&base, "snapshot", "/missing.txt").is_none());
        assert!(hidden.locate(&base, "snapshot", "/.hidden.txt").is_none());
        let only_folders = options(serde_json::json!({"path": "/", "limit": 2, "foldersOnly": true}));
        assert!(data.locate(&only_folders, "snapshot", "/a.txt").is_none());
        assert!(data.locate(&only_folders, "snapshot", "/b").is_some());
        let filtered = options(serde_json::json!({"path": "/", "limit": 2, "query": "a"}));
        assert!(data.locate(&filtered, "snapshot", "/b").is_none());
        assert!(data.locate(&filtered, "snapshot", "/a.txt").is_some());
        Ok(())
    }

    #[tokio::test]
    async fn a_summary_has_the_order_the_filter_and_the_pages_of_the_full_listing() -> TestResult {
        let clock = Arc::new(FakeClockUtc::new(Timestamp::now() + SignedDuration::from_secs(10)));
        let (_dir, state) = crate::service::library::mutation::tests::state_with_clock(Default::default(), clock).await?;
        let root = &state.conf.libraries[0].path;
        for name in ["folder2", "folder10", ".hidden"] {
            std::fs::create_dir(root.join(name))?;
        }
        for name in ["a2.txt", "a10.txt", "Ａ.zip", "が.txt", "か\u{3099}.txt"] {
            std::fs::write(root.join(name), b"x")?;
        }
        let scope = scope(&["test/"], false, false);
        for sort in ["name", "kind"] {
            for order in ["asc", "desc"] {
                for folders_first in [false, true] {
                    for kinds in [&[][..], &["folder", "archive"]] {
                        for include_hidden in [false, true] {
                            for query in ["", "a", "が"] {
                                for offset in [0, 2, 50] {
                                    let conditions = Conditions {
                                        include_hidden,
                                        folders_first,
                                        query: Some(query),
                                        kinds,
                                        sort: Some(sort),
                                        order: Some(order),
                                        offset,
                                        limit: Some(2),
                                        ..Default::default()
                                    };
                                    let expected = state.library.list_entries(&scope, &HashMap::new(), &conditions.options()).await?;
                                    let options = SummaryOptions::from_entries(&conditions.request(), &state.conf.libraries)?;
                                    let actual = state.library.list_folder_summaries("test", "/", &options).await?;
                                    assert_eq!((actual.total_count, actual.offset), (expected.total_count, expected.offset));
                                    assert_eq!(
                                        actual.entries.iter().map(|entry| (&entry.path, entry.kind)).collect::<Vec<_>>(),
                                        expected.entries.iter().map(|scoped| (&scoped.entry.path, scoped.entry.kind())).collect::<Vec<_>>()
                                    );
                                    assert!(!serde_json::to_string(&actual)?.contains("metadata"));
                                }
                            }
                        }
                    }
                }
            }
        }
        let by_size = Conditions {
            sort: Some("size"),
            ..Default::default()
        }
        .request();
        assert!(SummaryOptions::from_entries(&by_size, &state.conf.libraries).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn detail_batch_keeps_broken_links_and_reports_partial_failure() -> TestResult {
        let (_dir, state) = crate::service::library::mutation::tests::state().await?;
        let root = &state.conf.libraries[0].path;
        std::fs::write(root.join("known.txt"), b"known")?;
        std::os::unix::fs::symlink(root.join("absent"), root.join("broken"))?;
        let details = state.library.entry_details("test", &["/known.txt".into(), "/broken".into(), "/absent".into()]).await?;
        assert_eq!(details.len(), 3);
        assert_eq!(details[0].detail.as_ref().unwrap().metadata.size, 5);
        assert_eq!(details[1].detail.as_ref().unwrap().kind(), EntryType::Link);
        assert_eq!(details[2].error.as_deref().map(|error| error.kind().clone()), Some(ErrorKind::NotFound));
        for result in details {
            assert_ne!(result.detail.is_some(), result.error.is_some());
        }
        assert!(state.library.entry_details("test", &[]).await.is_err());
        assert!(state.library.entry_details("test", &["/x/../known.txt".into(), "/known.txt".into()]).await.is_err());
        assert!(state.library.entry_details("test", &["/../escape".into()]).await.is_err());
        assert!(state.library.entry_details("test", &vec!["/known.txt".to_string(); 201]).await.is_err());
        assert!(state.library.entry_details("missing-library", &["/known.txt".into()]).await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn archive_summary_and_detail_preserve_namespace_and_readonly() -> TestResult {
        let (_dir, state) = crate::service::library::mutation::tests::state().await?;
        let archive = state.conf.libraries[0].path.join("test.7z");
        let mut writer = sevenz_rust2::ArchiveWriter::create(&archive)?;
        for (name, bytes) in [("dir/a.txt", b"abc".as_slice()), ("hint.zip", b"not opened".as_slice())] {
            writer.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(std::io::Cursor::new(bytes.to_vec())))?;
        }
        writer.finish()?;
        let conditions = Conditions {
            folders_first: true,
            sort: Some("name"),
            ..Default::default()
        };
        let full = state
            .library
            .list_entries(&scope(&["test/test.7z"], false, false), &HashMap::new(), &conditions.options())
            .await?;
        let summary = SummaryOptions::from_entries(&conditions.request(), &state.conf.libraries)?;
        let summary = state.library.list_folder_summaries("test", "/test.7z", &summary).await?;
        assert_eq!(summary.total_count, full.total_count);
        assert_eq!(
            summary.entries.iter().map(|entry| &entry.path).collect::<Vec<_>>(),
            full.entries.iter().map(|scoped| &scoped.entry.path).collect::<Vec<_>>()
        );
        assert!(summary.entries.iter().any(|entry| entry.path == "/test.7z/hint.zip" && entry.archive));
        let result = state.library.entry_details("test", &["/test.7z/dir/a.txt".into()]).await?;
        let detail = result[0].detail.as_ref().unwrap();
        assert_eq!(detail.path, "/test.7z/dir/a.txt");
        assert_eq!(detail.metadata.size, 3);
        assert!(detail.metadata.readonly);
        Ok(())
    }

    #[tokio::test]
    async fn invalidated_summary_flight_cannot_restore_old_cache() -> TestResult {
        let clock = Arc::new(FakeClockUtc::new(Timestamp::now()));
        let index = self::index(clock.clone());
        let key = SummaryKey::new("test", Path::new("/library"), "/", &options(serde_json::json!({"path":"/"})))?;
        let version = Some(SnapshotVersion::Local(Some(clock.now() - SignedDuration::from_secs(10))));
        let (send, receive) = futures::channel::oneshot::channel();
        let mut old = index
            .get_or_scan(key.clone(), version.clone(), move || async move {
                receive.await.unwrap();
                Ok(data())
            })
            .boxed();
        assert!(poll!(old.as_mut()).is_pending());
        index.invalidate(&invalidation("test", "/changed")).await;
        let current = index.get_or_scan(key.clone(), version.clone(), || async { Ok(data()) }).await?;
        send.send(()).unwrap();
        assert_ne!(old.await?.id, current.id);
        let cached = index.get_or_scan(key, version, || async { panic!("fresh summary must be reused") }).await?;
        assert_eq!(cached.id, current.id);
        Ok(())
    }

    struct DropProbe(Arc<AtomicBool>);
    impl Drop for DropProbe {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn cancelling_all_summary_waiters_drops_the_scan() {
        let index = self::index(Arc::new(FakeClockUtc::new(Timestamp::now())));
        let key = SummaryKey::new("test", Path::new("/library"), "/", &options(serde_json::json!({"path":"/"}))).unwrap();
        let dropped = Arc::new(AtomicBool::new(false));
        let flag = dropped.clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let mut first = index
            .get_or_scan(key.clone(), None, move || async move {
                count.fetch_add(1, Ordering::SeqCst);
                let _guard = DropProbe(flag);
                futures::future::pending::<()>().await;
                Ok(data())
            })
            .boxed();
        assert!(poll!(first.as_mut()).is_pending());
        let mut second = index.get_or_scan(key, None, || async { panic!("must share existing flight") }).boxed();
        assert!(poll!(second.as_mut()).is_pending());
        drop(first);
        assert!(!dropped.load(Ordering::SeqCst));
        drop(second);
        assert!(dropped.load(Ordering::SeqCst));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
