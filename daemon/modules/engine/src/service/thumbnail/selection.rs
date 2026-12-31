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
    core::{media::MediaKind, nfs::driver::archive::ArchiveIdentity, work::IoScope},
    model::{FsEntryKind, NaturalOrder, NestedPathBuf},
    perf_span,
    prelude::*,
    service::storage::{ResolvedStoragePath, SymlinkPolicy},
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
}

impl RepresentativeSelection {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(SelectionState::default())),
            flights: SingleFlight::new(),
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

    async fn version(folder: &ResolvedStoragePath, io: IoScope<'_>) -> Result<Option<Version>> {
        if let Some(identity) = folder.archive_identity() {
            return Ok(Some(Version::Archive(identity)));
        }
        let entry = folder.get_entry(SymlinkPolicy::Follow, io).await?;
        Ok(entry
            .meta
            .modified
            .filter(|modified| Timestamp::now() - *modified >= SignedDuration::from_secs(2))
            .map(Version::Local))
    }

    pub async fn select(&self, folder: &ResolvedStoragePath, io: IoScope<'_>) -> Result<ResolvedStoragePath> {
        self.select_traced(folder, io).instrument(perf_span!("representative_selection", cache_hit = Empty)).await
    }

    async fn select_traced(&self, folder: &ResolvedStoragePath, io: IoScope<'_>) -> Result<ResolvedStoragePath> {
        let key = SelectionKey {
            path: folder.path().to_nested_path_buf(),
            version: Self::version(folder, io).await?,
        };
        if let Some(path) = self.state.lock().get(&key, Instant::now()) {
            Span::current().record("cache_hit", true);
            return Self::target(folder, path);
        }
        Span::current().record("cache_hit", false);

        // The lookup is shared by its waiters and outlives this call, so it does not borrow the scope of the caller.
        let io = IoScope::detached(io.class());
        let (state, owned, flight_key) = (self.state.clone(), folder.clone(), key.clone());
        let result = self
            .flights
            .run(key, async move {
                let lookup = Lookup::start(&state, &flight_key.path);
                // 登録直前に別の flight が公開した場合も、再走査しない。
                if let Some(path) = state.lock().get(&flight_key, Instant::now()) {
                    return Ok(path);
                }
                let best = Self::scan(&owned, io).await?;
                let current_version = Self::version(&owned, io).await?;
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
    async fn scan(folder: &ResolvedStoragePath, io: IoScope<'_>) -> Result<Option<String>> {
        let span = perf_span!("representative_scan", entry_count = Empty, has_candidate = Empty);
        async {
            let mut entries = folder.find_entry_summaries(io).await?;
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
    use std::{
        path::{Path, PathBuf},
        str::FromStr,
        time::SystemTime,
    };

    use rand::{SeedableRng as _, rngs::ChaCha20Rng};
    use testresult::TestResult;

    use omnius_core_base::{
        clock::ClockUtc,
        tsid::{TsidProvider, TsidProviderImpl},
    };

    use crate::{
        core::{
            nfs::driver::{archive::ArchiveRuntime, local::FileStorageLocal},
            work::{IoPools, WorkClass, WorkPermit},
        },
        service::storage::StorageService,
    };

    use super::*;

    struct Fixture {
        root: tempfile::TempDir,
        fs: StorageService,
        io_pools: Arc<IoPools>,
        selection: Arc<RepresentativeSelection>,
    }

    impl Fixture {
        fn new() -> TestResult<Self> {
            let ids: Arc<Mutex<dyn TsidProvider + Send + Sync>> = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16)));
            let io_pools = Arc::new(IoPools::default());
            let runtime = ArchiveRuntime::new(Default::default(), io_pools.clone())?;
            Ok(Self {
                root: tempfile::tempdir()?,
                fs: StorageService::new(Arc::new(FileStorageLocal::new(ids, io_pools.clone())), Arc::new(runtime)),
                io_pools,
                selection: Arc::new(RepresentativeSelection::new()),
            })
        }

        /// Makes a folder that holds `a.png`, and gives it an old modification time so that its selection is held.
        fn album(&self, name: &str) -> TestResult<PathBuf> {
            let path = self.root.path().join(name);
            std::fs::create_dir_all(&path)?;
            std::fs::write(path.join("a.png"), b"x")?;
            set_modified(&path, OLD)?;
            Ok(path)
        }

        /// The name of the image selected for `path`, or `None` when the folder has none.
        async fn select(&self, path: &Path) -> TestResult<Option<String>> {
            match self.selection.select(&self.resolve(path).await?, IoScope::detached(WorkClass::Foreground)).await {
                Ok(selected) => Ok(selected.path().as_str().rsplit(['/', '\\']).next().map(str::to_string)),
                Err(error) if *error.kind() == ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.into()),
            }
        }

        async fn resolve(&self, path: &Path) -> TestResult<ResolvedStoragePath> {
            Ok(self.fs.resolve_entry(&NestedPathBuf::try_from(path)?, IoScope::detached(WorkClass::Foreground)).await?)
        }

        fn spawn_select(&self, folder: &ResolvedStoragePath) -> tokio::task::JoinHandle<Result<ResolvedStoragePath>> {
            let (selection, folder) = (self.selection.clone(), folder.clone());
            tokio::spawn(async move { selection.select(&folder, IoScope::detached(WorkClass::Foreground)).await })
        }

        /// Takes every permit of the listing streams, so that a lookup that starts stays before its scan.
        fn hold_scans(&self) -> Vec<WorkPermit<'static>> {
            std::iter::from_fn(|| self.io_pools.streams().try_acquire(IoScope::detached(WorkClass::Foreground))).collect()
        }

        async fn until_lookups_started(&self, count: u64) -> TestResult {
            let started = async {
                while self.selection.state.lock().next_lookup < count {
                    tokio::task::yield_now().await;
                }
            };
            Ok(tokio::time::timeout(Duration::from_secs(30), started).await?)
        }
    }

    const OLD: SystemTime = SystemTime::UNIX_EPOCH;

    fn set_modified(path: &Path, modified: SystemTime) -> TestResult {
        Ok(std::fs::set_times(path, std::fs::FileTimes::new().set_modified(modified))?)
    }

    /// Adds `0.png`, which comes first in the natural order, and keeps the modification time of the folder.
    /// From then on a scan selects `0.png`, and a held selection stays what it was.
    fn add_unnoticed_image(folder: &Path) -> TestResult {
        let modified = std::fs::metadata(folder)?.modified()?;
        std::fs::write(folder.join("0.png"), b"x")?;
        set_modified(folder, modified)
    }

    fn key(name: &str) -> SelectionKey {
        SelectionKey {
            path: NestedPathBuf::from_str(name).unwrap(),
            version: Some(Version::Local(Timestamp::from_second(100).unwrap())),
        }
    }

    #[test]
    fn a_held_selection_expires_and_is_evicted_when_it_is_the_least_recently_used() {
        let mut state = SelectionState::default();
        let now = Instant::now();
        state.put(key("/read"), None, now);
        for i in 0..CAPACITY - 1 {
            state.put(key(&format!("/{i}")), Some("image.png".into()), now);
        }
        assert_eq!(state.get(&key("/read"), now + TTL - Duration::from_secs(1)), Some(None));
        state.put(key("/last"), None, now);
        assert_eq!(state.entries.len(), CAPACITY);
        assert_eq!(state.get(&key("/0"), now), None, "the least recently used selection is evicted");
        assert_eq!(state.get(&key("/read"), now + TTL), None, "a read does not extend the lifetime");
    }

    #[tokio::test]
    async fn selects_the_first_image_of_the_folder_itself_in_natural_order() -> TestResult {
        let fixture = Fixture::new()?;
        let root = fixture.root.path();
        std::fs::create_dir(root.join("sub"))?;
        for name in ["10.png", "2.png", ".0.png", "0.txt", "sub/0.png"] {
            std::fs::write(root.join(name), b"x")?;
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink("10.png", root.join("1.png"))?;
        assert_eq!(fixture.select(root).await?.as_deref(), Some("2.png"));
        Ok(())
    }

    #[tokio::test]
    async fn holds_a_selection_until_the_modification_time_changes() -> TestResult {
        let fixture = Fixture::new()?;
        let album = fixture.album("album")?;
        let empty = fixture.root.path().join("empty");
        std::fs::create_dir(&empty)?;
        set_modified(&empty, OLD)?;
        for (folder, held) in [(&album, Some("a.png")), (&empty, None)] {
            assert_eq!(fixture.select(folder).await?.as_deref(), held);
            add_unnoticed_image(folder)?;
            assert_eq!(fixture.select(folder).await?.as_deref(), held);
            set_modified(folder, OLD + Duration::from_secs(1))?;
            assert_eq!(fixture.select(folder).await?.as_deref(), Some("0.png"));
        }
        Ok(())
    }

    /// The folder that the link names holds the images, so it is that folder that changes, and not the link.
    #[cfg(unix)]
    #[tokio::test]
    async fn holds_the_selection_of_a_linked_folder_until_the_target_changes() -> TestResult {
        let fixture = Fixture::new()?;
        let album = fixture.album("album")?;
        let link = fixture.root.path().join("link");
        std::os::unix::fs::symlink(&album, &link)?;
        // An old link, whose own time would let a selection be held whatever the target does.
        let old = rustix::fs::Timespec { tv_sec: 0, tv_nsec: 0 };
        let times = rustix::fs::Timestamps {
            last_access: old,
            last_modification: old,
        };
        rustix::fs::utimensat(rustix::fs::CWD, &link, &times, rustix::fs::AtFlags::SYMLINK_NOFOLLOW)?;

        assert_eq!(fixture.select(&link).await?.as_deref(), Some("a.png"));
        add_unnoticed_image(&album)?;
        assert_eq!(fixture.select(&link).await?.as_deref(), Some("a.png"));
        set_modified(&album, OLD + Duration::from_secs(1))?;
        assert_eq!(fixture.select(&link).await?.as_deref(), Some("0.png"));
        Ok(())
    }

    #[tokio::test]
    async fn does_not_hold_the_selection_of_a_folder_that_may_still_be_changing() -> TestResult {
        let fixture = Fixture::new()?;
        let album = fixture.album("album")?;
        set_modified(&album, SystemTime::now() + Duration::from_secs(60))?;
        assert_eq!(fixture.select(&album).await?.as_deref(), Some("a.png"));
        add_unnoticed_image(&album)?;
        assert_eq!(fixture.select(&album).await?.as_deref(), Some("0.png"));
        Ok(())
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn does_not_hold_a_failed_scan() -> TestResult {
        let fixture = Fixture::new()?;
        let album = fixture.album("album")?;
        let socket = std::os::unix::net::UnixListener::bind(album.join("socket"))?;
        set_modified(&album, OLD)?;
        let folder = fixture.resolve(&album).await?;
        let error = fixture
            .selection
            .select(&folder, IoScope::detached(WorkClass::Foreground))
            .await
            .err()
            .ok_or("a socket is not supported")?;
        assert_eq!(*error.kind(), ErrorKind::UnsupportedType);

        drop(socket);
        std::fs::remove_file(album.join("socket"))?;
        set_modified(&album, OLD)?;
        assert_eq!(fixture.select(&album).await?.as_deref(), Some("a.png"));
        Ok(())
    }

    #[tokio::test]
    async fn a_change_forgets_the_selections_it_can_affect_and_keeps_the_others() -> TestResult {
        // `albumx` only starts like `album`.
        for (changed, expected) in [("album/a.png", vec!["album"]), ("album", vec!["", "album", "album/inner"])] {
            let fixture = Fixture::new()?;
            let root = fixture.root.path();
            let names = ["", "album", "album/inner", "albumx", "other"];
            for name in names {
                fixture.album(name)?;
            }
            for name in names {
                set_modified(&root.join(name), OLD)?;
                assert_eq!(fixture.select(&root.join(name)).await?.as_deref(), Some("a.png"));
                add_unnoticed_image(&root.join(name))?;
            }

            fixture.selection.changed(&root.join(changed));
            let mut selected_again = Vec::new();
            for name in names {
                if fixture.select(&root.join(name)).await?.as_deref() == Some("0.png") {
                    selected_again.push(name);
                }
            }
            assert_eq!(selected_again, expected, "{changed} changed");
        }
        Ok(())
    }

    #[tokio::test]
    async fn forgetting_one_target_keeps_the_others() -> TestResult {
        let fixture = Fixture::new()?;
        let (first, second) = (fixture.album("first")?, fixture.album("second")?);
        for album in [&first, &second] {
            fixture.select(album).await?;
            add_unnoticed_image(album)?;
        }
        fixture.selection.forget_target(&NestedPathBuf::try_from(first.as_path())?);
        assert_eq!(fixture.select(&first).await?.as_deref(), Some("0.png"));
        assert_eq!(fixture.select(&second).await?.as_deref(), Some("a.png"));
        Ok(())
    }

    // The tests below read the internal state, because the order of a lookup and a change is not visible from outside.

    #[tokio::test]
    async fn a_lookup_that_began_before_a_change_is_not_held() -> TestResult {
        let fixture = Fixture::new()?;
        let album = fixture.album("album")?;
        let folder = fixture.resolve(&album).await?;
        let held = fixture.hold_scans();
        let lookup = fixture.spawn_select(&folder);
        fixture.until_lookups_started(1).await?;
        fixture.selection.changed(&album.join("a.png"));
        drop(held);
        lookup.await??;

        add_unnoticed_image(&album)?;
        assert_eq!(fixture.select(&album).await?.as_deref(), Some("0.png"));
        Ok(())
    }

    #[tokio::test]
    async fn a_request_after_a_change_does_not_join_the_lookup_that_began_before_it() -> TestResult {
        let fixture = Fixture::new()?;
        let album = fixture.album("album")?;
        let folder = fixture.resolve(&album).await?;
        let held = fixture.hold_scans();
        let before = fixture.spawn_select(&folder);
        fixture.until_lookups_started(1).await?;
        fixture.selection.changed(&album.join("a.png"));
        let after = fixture.spawn_select(&folder);
        fixture.until_lookups_started(2).await?;
        drop(held);
        before.await??;
        after.await??;

        add_unnoticed_image(&album)?;
        assert_eq!(fixture.select(&album).await?.as_deref(), Some("a.png"), "the later lookup is held");
        assert!(fixture.selection.state.lock().running.is_empty(), "both lookups left the registration");
        Ok(())
    }

    #[tokio::test]
    async fn waiters_share_one_lookup_after_the_first_of_them_is_cut() -> TestResult {
        let fixture = Fixture::new()?;
        let folder = fixture.resolve(&fixture.album("album")?).await?;
        let held = fixture.hold_scans();
        let first = fixture.spawn_select(&folder);
        fixture.until_lookups_started(1).await?;
        let mut rest = (0..4)
            .map(|_| Box::pin(fixture.selection.select(&folder, IoScope::detached(WorkClass::Foreground))))
            .collect::<Vec<_>>();
        for waiter in &mut rest {
            assert!(futures::poll!(waiter).is_pending());
        }
        first.abort();
        assert!(first.await.is_err_and(|error| error.is_cancelled()));
        drop(held);
        futures::future::try_join_all(rest).await?;
        assert_eq!(fixture.selection.state.lock().next_lookup, 1);
        Ok(())
    }
}
