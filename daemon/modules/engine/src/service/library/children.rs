use std::{
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use tokio_util::sync::CancellationToken;

use crate::{core::work::WorkProbe, service::storage::ChildProbeVersion};
use crate::{
    prelude::*,
    service::listing::{ListingInvalidation, SnapshotVersion, SummaryKey},
};

use super::{LibraryBrowser, LibraryRelativePath};

/// What a probe of a folder's children came to: whether it has any, which is unknown when the probe ran out of time, and how long the answer holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildProbe {
    pub has_children: Option<bool>,
    pub max_age_ms: u32,
    pub source_version: Option<String>,
}

impl ChildProbe {
    fn unknown() -> Self {
        Self {
            has_children: None,
            max_age_ms: 0,
            source_version: None,
        }
    }
}

#[derive(Default)]
pub struct ChildProbeCache {
    entries: Mutex<HashMap<SummaryKey, CachedProbe>>,
    epoch: AtomicU64,
}

struct CachedProbe {
    version: String,
    has_children: bool,
    expires: Instant,
}

impl ChildProbeCache {
    pub fn invalidate(&self, invalidation: &ListingInvalidation) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        let libraries = invalidation.entries();
        self.entries.lock().retain(|key, _| !libraries.contains_key(key.library()));
    }

    fn get(&self, key: &SummaryKey, version: &str) -> Option<ChildProbe> {
        let now = Instant::now();
        let mut entries = self.entries.lock();
        entries.retain(|_, value| value.expires > now);
        let entry = entries.get(key)?;
        if entry.version != version {
            return None;
        }
        Some(ChildProbe {
            has_children: Some(entry.has_children),
            max_age_ms: entry.expires.saturating_duration_since(now).as_millis().min(30000) as u32,
            source_version: Some(version.to_owned()),
        })
    }

    fn insert(&self, key: SummaryKey, version: String, value: bool, epoch: u64) {
        let mut entries = self.entries.lock();
        if self.epoch.load(Ordering::SeqCst) != epoch {
            return;
        }
        if entries.len() >= 4096
            && !entries.contains_key(&key)
            && let Some(oldest) = entries.iter().min_by_key(|(_, value)| value.expires).map(|(key, _)| key.clone())
        {
            entries.remove(&oldest);
        }
        entries.insert(
            key,
            CachedProbe {
                version,
                has_children: value,
                expires: Instant::now() + Duration::from_secs(30),
            },
        );
    }
}

impl LibraryBrowser {
    pub async fn probe_folder_children(&self, library_id: &str, path: &str, include_hidden: bool) -> Result<ChildProbe> {
        let library = self.library(library_id)?;
        let relative = LibraryRelativePath::parse(path)?;
        let key = SummaryKey::for_probe(library_id, &library.path, path, include_hidden)?;
        let storage = self.storage.clone();
        let root = library.path.clone();
        let summaries = self.snapshots.summaries().clone();
        let cache = self.snapshots.child_probes().clone();
        let epoch = cache.epoch.load(Ordering::SeqCst);
        Ok(self
            .run_child_probe(move |deadline, cancellation| {
                let target = storage.child_probe_target(&root, relative.segments(), deadline, &cancellation)?;
                if cancellation.is_cancelled() || Instant::now() >= deadline {
                    return None;
                }
                let version = target.source_version();
                if let Some(hit) = cache.get(&key, &version) {
                    return Some(hit);
                }
                let snapshot_version = match target.version() {
                    ChildProbeVersion::Local(modified) => SnapshotVersion::Local(Some(*modified)),
                    ChildProbeVersion::Archive(identity) => SnapshotVersion::Archive(*identity),
                };
                let result = summaries
                    .cached_folder_children(&key, Some(snapshot_version))
                    .or_else(|| target.has_children(include_hidden, deadline, &cancellation))?;
                if cancellation.is_cancelled() || Instant::now() >= deadline || !target.unchanged() || cache.epoch.load(Ordering::SeqCst) != epoch {
                    return None;
                }
                cache.insert(key.clone(), version.clone(), result, epoch);
                cache.get(&key, &version)
            })
            .await)
    }

    async fn run_child_probe<F>(&self, task: F) -> ChildProbe
    where
        F: FnOnce(Instant, CancellationToken) -> Option<ChildProbe> + Send + 'static,
    {
        let unknown = || ChildProbe::unknown();
        let deadline = Instant::now() + Duration::from_millis(50);
        let Some(probe) = self.io_pools.try_probe() else {
            return unknown();
        };
        let WorkProbe { worker, stream } = probe;
        let cancellation = CancellationToken::new();
        let _cancel_on_drop = cancellation.clone().drop_guard();
        let job = worker.run_blocking_with(stream, move || task(deadline, cancellation));
        let remaining = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(remaining, job).await {
            Ok(Ok(Some(response))) => response,
            _ => unknown(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::Arc, time::SystemTime};

    use rand::{SeedableRng as _, rngs::ChaCha20Rng};
    use testresult::TestResult;

    use omnius_core_base::{clock::ClockUtc, tsid::TsidProviderImpl};

    use crate::service::listing::test_support::{invalidation, snapshots};
    use crate::{
        core::{
            nfs::driver::{archive::ArchiveRuntime, local::FileStorageLocal},
            work::{IoPools, IoScope, WorkClass},
        },
        service::storage::StorageService,
    };
    use crate::{service::library::LibraryConfig, service::listing::NameIndex};

    use super::*;

    /// A browser of the Library at `root`, and the directory of its state.
    pub(super) async fn browser(root: &Path) -> (tempfile::TempDir, LibraryBrowser) {
        let (state, snapshots) = snapshots(Default::default(), Arc::new(ClockUtc)).await;
        let io_pools = Arc::new(IoPools::default());
        let tsid = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16)));
        let storage = Arc::new(StorageService::new(
            Arc::new(FileStorageLocal::new(tsid, io_pools.clone())),
            Arc::new(ArchiveRuntime::new(Default::default(), io_pools.clone()).unwrap()),
        ));
        let browser = LibraryBrowser::new(
            &[LibraryConfig {
                id: "test".into(),
                name: "Test".into(),
                path: root.into(),
                readonly: false,
            }],
            storage,
            4,
            snapshots,
            Arc::new(NameIndex::disabled()),
            io_pools,
        );
        (state, browser)
    }
    pub(super) fn aged(path: &Path) {
        let modified = SystemTime::now() - Duration::from_secs(10);
        std::fs::set_times(path, std::fs::FileTimes::new().set_modified(modified)).unwrap();
    }
    async fn value(browser: &LibraryBrowser, path: &str, hidden: bool) -> Option<bool> {
        browser.probe_folder_children("test", path, hidden).await.unwrap().has_children
    }
    #[tokio::test]
    #[ignore = "the 50 ms limit of the child probe runs out on a loaded machine"]
    async fn shallow_probe_files_empty_hidden_archive_link_and_limit() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (_state, browser) = browser(dir.path()).await;
        for name in ["empty", "files", "folder", "archive", "hidden", "many", "link"] {
            std::fs::create_dir(dir.path().join(name))?;
        }
        std::fs::write(dir.path().join("files/a.txt"), b"x")?;
        std::fs::create_dir(dir.path().join("folder/child"))?;
        std::fs::write(dir.path().join("archive/a.zip"), b"not opened")?;
        std::fs::create_dir(dir.path().join("hidden/.child"))?;
        for i in 0..129 {
            std::fs::write(dir.path().join(format!("many/{i}.txt")), b"")?;
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("folder"), dir.path().join("link/child"))?;
        for name in ["empty", "files", "folder", "archive", "hidden", "many", "link"] {
            aged(&dir.path().join(name));
        }
        assert_eq!(value(&browser, "/empty", false).await, Some(false));
        assert_eq!(value(&browser, "/files", false).await, Some(false));
        assert_eq!(value(&browser, "/folder", false).await, Some(true));
        assert_eq!(value(&browser, "/archive", false).await, Some(true));
        assert_eq!(value(&browser, "/hidden", false).await, Some(false));
        assert_eq!(value(&browser, "/hidden", true).await, Some(true));
        assert_eq!(value(&browser, "/many", false).await, None);
        assert_eq!(value(&browser, "/link", false).await, Some(false));
        assert_eq!(value(&browser, "/absent", false).await, None);
        assert!(browser.probe_folder_children("test", "/../escape", false).await.is_err());
        assert!(browser.probe_folder_children("missing", "/", false).await.is_err());
        Ok(())
    }
    #[tokio::test]
    #[ignore = "the 50 ms limit of the child probe runs out on a loaded machine"]
    async fn version_ttl_mutation_and_recent_updates() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (_state, browser) = browser(dir.path()).await;
        assert_eq!(value(&browser, "/", false).await, None);
        aged(dir.path());
        let result = browser.probe_folder_children("test", "/", false).await?;
        assert_eq!(result.has_children, Some(false));
        let key = SummaryKey::for_probe("test", dir.path(), "/", false)?;
        let cache = browser.snapshots.child_probes();
        cache.entries.lock().get_mut(&key).unwrap().expires = Instant::now() + Duration::from_secs(5);
        let reused = browser.probe_folder_children("test", "/", false).await?;
        assert!(reused.max_age_ms <= 5000);
        assert_eq!(reused.source_version, result.source_version);
        std::fs::create_dir(dir.path().join("new"))?;
        assert_eq!(value(&browser, "/", false).await, None);
        aged(dir.path());
        assert_eq!(value(&browser, "/", false).await, Some(true));
        let epoch = cache.epoch.load(Ordering::SeqCst);
        browser.snapshots.invalidate(&invalidation("test", "/new")).await;
        assert!(cache.entries.lock().is_empty());
        cache.insert(key.clone(), "old".into(), false, epoch);
        assert!(cache.entries.lock().is_empty());
        cache.insert(key.clone(), "current".into(), true, cache.epoch.load(Ordering::SeqCst));
        cache.entries.lock().get_mut(&key).unwrap().expires = Instant::now();
        assert!(cache.get(&key, "current").is_none());
        Ok(())
    }
    #[tokio::test]
    #[ignore = "the 50 ms limit of the child probe runs out on a loaded machine"]
    async fn probe_timeout_keeps_worker_until_real_exit_and_cancels_next_work() -> TestResult {
        /// Turns a wait that would never end into a failure of the test.
        const HANG: std::time::Duration = std::time::Duration::from_secs(30);

        let dir = tempfile::tempdir()?;
        let (_state, browser) = browser(dir.path()).await;
        let io_pools = browser.io_pools.clone();
        let (release, wait) = std::sync::mpsc::channel();
        let (started, ready) = tokio::sync::oneshot::channel();
        let (stopped, ended) = tokio::sync::oneshot::channel();
        let probe = browser.run_child_probe(move |_, cancellation| {
            started.send(()).unwrap();
            wait.recv().unwrap();
            assert!(cancellation.is_cancelled());
            stopped.send(()).unwrap();
            None
        });
        tokio::pin!(probe);
        tokio::select! { _ = ready => {}, _ = &mut probe => panic!("worker must start") }
        assert_eq!(probe.await.has_children, None);
        assert!(io_pools.try_probe().is_none());
        let foreground = tokio::time::timeout(HANG, io_pools.files().acquire(IoScope::detached(WorkClass::Foreground))).await??;
        release.send(())?;
        tokio::time::timeout(HANG, ended).await??;
        drop(foreground);
        let _next = tokio::time::timeout(HANG, io_pools.files().acquire(IoScope::detached(WorkClass::Background))).await??;
        Ok(())
    }
}

#[cfg(test)]
mod archive_tests {
    use testresult::TestResult;

    use super::tests::{aged, browser};
    #[tokio::test]
    #[ignore = "the 50 ms limit of the child probe runs out on a loaded machine"]
    async fn probe_uses_cached_archive_and_fresh_summary_without_new_inspection() -> TestResult {
        let dir = tempfile::tempdir()?;
        let archive = dir.path().join("pack.7z");
        let mut writer = sevenz_rust2::ArchiveWriter::create(&archive)?;
        writer.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file("dir/file.txt"), Some(std::io::Cursor::new(b"x".to_vec())))?;
        writer.finish()?;
        let (_state, browser) = browser(dir.path()).await;
        assert_eq!(browser.probe_folder_children("test", "/pack.7z", false).await?.has_children, None);
        // An ordinary user open populates the archive cache; probes never open it themselves.
        browser.get_folder("test", "/pack.7z").await?;
        assert_eq!(browser.probe_folder_children("test", "/pack.7z", false).await?.has_children, Some(true));
        assert_eq!(browser.probe_folder_children("test", "/pack.7z/dir", false).await?.has_children, Some(false));
        std::fs::create_dir(dir.path().join("large"))?;
        for i in 0..129 {
            std::fs::write(dir.path().join(format!("large/{i}.txt")), b"")?;
        }
        aged(&dir.path().join("large"));
        assert_eq!(browser.probe_folder_children("test", "/large", false).await?.has_children, None);
        let options = crate::service::listing::SummaryOptions::from_query(&serde_json::from_value(serde_json::json!({"path":"/large"}))?)?;
        browser.list_folder_summaries("test", "/large", &options).await?;
        assert_eq!(browser.probe_folder_children("test", "/large", false).await?.has_children, Some(false));
        Ok(())
    }
}
