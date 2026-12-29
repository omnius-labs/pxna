use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use jiff::Timestamp;
use tokio::{
    fs::File as TokioFile,
    io::{AsyncWriteExt as _, BufWriter},
};

use omnius_core_base::tsid::TsidProvider;

use crate::{
    core::nfs::{ConflictPolicy, ConflictRename, DiskSync, Publish},
    prelude::*,
};

/// staging file の名前の接頭辞。先頭がドットであり、`includeHidden=false` の既定では listing に現れない。
const STAGING_PREFIX: &str = ".pxna-tmp-";

/// 孤児と見なすまでの経過時間。
const STAGING_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// How long a directory is not swept again.
///
/// A sweep reads the whole directory, so one for every file would make a copy of many files into a large folder slow.
const SWEEP_INTERVAL: Duration = STAGING_MAX_AGE;

/// The paths of the staging files that this process has in use.
type LivePaths = Arc<Mutex<HashSet<PathBuf>>>;

/// Makes the staging files of this process, and removes the ones that a stopped process left behind.
pub struct StagingArea {
    tsid_provider: Arc<Mutex<dyn TsidProvider + Send + Sync>>,
    live: LivePaths,
    sweeps: Mutex<SweepSchedule>,
}

impl StagingArea {
    pub fn new(tsid_provider: Arc<Mutex<dyn TsidProvider + Send + Sync>>) -> Self {
        Self {
            tsid_provider,
            live: Default::default(),
            sweeps: Default::default(),
        }
    }

    /// Makes an empty staging file that can be published at `dst`.
    ///
    /// The file is in the directory of `dst`, so the rename that publishes it stays within one filesystem even if a mount is inside the Library.
    ///
    /// The first creation in a directory, and one after each [`SWEEP_INTERVAL`], also removes the orphans there.
    /// That is housekeeping, so its failure is only logged.
    ///
    /// The blocking task that creates the file also makes its owner and returns it.
    /// If the caller is dropped while the file is being created, the task still finishes, and the runtime drops the owner it returns,
    /// which removes the file. Opening the file and making the owner in two steps would leave a file without an owner in that case.
    pub async fn create(&self, dst: &Path) -> Result<StagingFile> {
        let (Some(dir), Some(_)) = (dst.parent(), dst.file_name()) else {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message(format!("destination names no file: {}", dst.display())));
        };
        if self.sweeps.lock().take_due(dir, Instant::now())
            && let Err(e) = self.sweep(dir).await
        {
            warn!(dir = ?dir, error = ?e, "failed to sweep orphaned staging files");
        }

        let path = dir.join(format!("{STAGING_PREFIX}{}", self.tsid_provider.lock().create()));
        let dst = dst.to_path_buf();
        let live = self.live.clone();

        tokio::task::spawn_blocking(move || -> Result<StagingFile> {
            let file = std::fs::File::options().write(true).create_new(true).open(&path)?;
            Ok(StagingFile {
                file: BufWriter::new(TokioFile::from_std(file)),
                path: StagingPath::register(path, live),
                dst,
            })
        })
        .await?
    }

    /// Removes the staging files in `dir` that this process does not use and that are older than [`STAGING_MAX_AGE`].
    async fn sweep(&self, dir: &Path) -> Result<()> {
        let older_than = SystemTime::now().checked_sub(STAGING_MAX_AGE).unwrap_or(SystemTime::UNIX_EPOCH);
        let mut read_dir = match tokio::fs::read_dir(dir).await {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };

        while let Some(entry) = read_dir.next_entry().await? {
            let path = entry.path();

            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !name.starts_with(STAGING_PREFIX) {
                continue;
            }
            if self.live.lock().contains(&path) {
                continue;
            }

            let meta = match entry.metadata().await {
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            if !meta.is_file() {
                continue;
            }
            if meta.modified().map(|m| m >= older_than).unwrap_or(true) {
                continue;
            }

            match tokio::fs::remove_file(&path).await {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }

        Ok(())
    }
}

/// When each directory was swept last.
#[derive(Default)]
struct SweepSchedule(HashMap<PathBuf, Instant>);

impl SweepSchedule {
    /// Whether `dir` is due for a sweep at `now`. If it is, this counts as the sweep, so a concurrent caller does not start another.
    fn take_due(&mut self, dir: &Path, now: Instant) -> bool {
        let recent = |at: &Instant| now.saturating_duration_since(*at) < SWEEP_INTERVAL;
        if self.0.get(dir).is_some_and(recent) {
            return false;
        }
        // Forget the directories that are due anyway, so that the map holds only those written to lately.
        self.0.retain(|_, at| recent(at));
        self.0.insert(dir.to_path_buf(), now);
        true
    }
}

/// An unpublished file that takes the name of its destination when it is published.
///
/// Dropping it removes the file, so content that did not go through [`publish`](Self::publish) never appears at the destination.
pub struct StagingFile {
    // Fields drop in this order. Windows cannot remove a file while a handle to it is open, so the handle goes first.
    file: BufWriter<TokioFile>,
    path: StagingPath,
    dst: PathBuf,
}

impl StagingFile {
    /// The destination it was made for. A conflict can still give the published file another name.
    pub fn dst(&self) -> &Path {
        &self.dst
    }

    /// 追記のみ。offset 指定のランダム書き込みは持たない。
    pub async fn write_all(&mut self, buf: &[u8]) -> Result<()> {
        self.file.write_all(buf).await?;
        Ok(())
    }

    /// Sets the modification time. A later write changes it again.
    pub async fn set_modified(&mut self, t: Timestamp) -> Result<()> {
        self.file.flush().await?;

        let path = self.path.0.clone();
        let time = SystemTime::try_from(t).map_err(|error| Error::from_error(error, ErrorKind::UnexpectedError))?;
        tokio::task::spawn_blocking(move || -> std::io::Result<()> { std::fs::File::options().write(true).open(&path)?.set_modified(time) }).await??;

        Ok(())
    }

    /// Forces the content and the modification time to the disk.
    ///
    /// A publication does not do this by itself. A power failure soon after one can lose the new content.
    pub async fn sync(&mut self) -> Result<()> {
        self.file.flush().await?;
        let file = self.file.get_ref().try_clone().await?.into_std().await;
        tokio::task::spawn_blocking(move || DiskSync::file(&file)).await??;
        Ok(())
    }

    /// Renames the file to its destination, following `conflict` where something is already there.
    pub async fn publish(mut self, conflict: ConflictPolicy) -> Result<Publish> {
        self.file.flush().await?;

        let Self { file, path, dst } = self;
        drop(file);
        // `path` is dropped after the rename. It removes a file that was not published, and finds nothing where one was.
        ConflictRename::apply(path.0.clone(), dst, conflict).await
    }
}

/// The path of a staging file in use. Dropping it removes the file, if it is still there, and ends the use.
struct StagingPath(PathBuf, LivePaths);

impl StagingPath {
    fn register(path: PathBuf, live: LivePaths) -> Self {
        live.lock().insert(path.clone());
        Self(path, live)
    }
}

impl Drop for StagingPath {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_file(&self.0)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            warn!(path = ?self.0, error = ?e, "failed to remove staging file");
        }
        self.1.lock().remove(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use rand::{SeedableRng as _, rngs::ChaCha20Rng};
    use testresult::TestResult;

    use omnius_core_base::{clock::ClockUtc, tsid::TsidProviderImpl};

    use super::*;

    fn area() -> StagingArea {
        StagingArea::new(Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16))))
    }

    /// The names of the files in `dir`, in order.
    fn names(dir: &Path) -> TestResult<Vec<String>> {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            names.push(entry?.file_name().to_string_lossy().into_owned());
        }
        names.sort();
        Ok(names)
    }

    /// Makes a file look as if it was left there longer ago than an orphan has to be.
    fn age(path: &Path) -> TestResult {
        let old = SystemTime::now() - STAGING_MAX_AGE - Duration::from_secs(60);
        std::fs::File::options().write(true).open(path)?.set_modified(old)?;
        Ok(())
    }

    #[tokio::test]
    async fn a_staging_file_is_beside_its_destination_until_it_is_published() -> TestResult {
        let dir = tempfile::tempdir()?;
        let dst = dir.path().join("photo.jpg");

        let mut staging = area().create(&dst).await?;
        staging.write_all(b"new").await?;
        let staged = names(dir.path())?;
        assert!(matches!(&staged[..], [name] if name.starts_with(STAGING_PREFIX)), "only the staging file: {staged:?}");

        staging.publish(ConflictPolicy::Fail).await?;
        assert_eq!(names(dir.path())?, ["photo.jpg"]);
        assert_eq!(std::fs::read(&dst)?, b"new");
        Ok(())
    }

    #[tokio::test]
    async fn a_staging_file_that_is_not_published_is_removed() -> TestResult {
        let dir = tempfile::tempdir()?;
        let dst = dir.path().join("photo.jpg");
        std::fs::write(&dst, b"old")?;
        let area = area();

        drop(area.create(&dst).await?);
        assert_eq!(names(dir.path())?, ["photo.jpg"], "dropped");

        for policy in [ConflictPolicy::Fail, ConflictPolicy::Skip] {
            let _ = area.create(&dst).await?.publish(policy).await;
            assert_eq!(names(dir.path())?, ["photo.jpg"], "{policy:?}");
        }
        assert_eq!(std::fs::read(&dst)?, b"old");
        Ok(())
    }

    /// Concurrency: a caller that is dropped while the file is being created must not leave the file behind.
    #[test]
    fn dropping_the_creation_of_a_staging_file_removes_it() -> TestResult {
        let dir = tempfile::tempdir()?;
        let area = area();
        let dst = dir.path().join("photo.jpg");

        // Polls the creation once, which starts the blocking open, and drops it, nearly always before the open returns.
        // Dropping the runtime waits for the blocking task, so the file must be gone by then.
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        runtime.block_on(async {
            // The first creation sweeps the directory, so that the next one starts with the open.
            drop(area.create(&dst).await?);
            let mut creation = std::pin::pin!(area.create(&dst));
            let _ = futures::poll!(creation.as_mut());
            Ok::<_, Error>(())
        })?;
        drop(runtime);

        assert_eq!(std::fs::read_dir(dir.path())?.count(), 0);
        assert!(area.live.lock().is_empty());
        Ok(())
    }

    /// Data loss: a sweep must leave files in use, recent orphans and the files of the user alone.
    #[tokio::test]
    async fn a_creation_removes_only_old_orphans() -> TestResult {
        let dir = tempfile::tempdir()?;
        let area = area();
        let dst = dir.path().join("a.jpg");

        let used = area.create(&dst).await?;
        let used_name = names(dir.path())?.remove(0);
        age(&dir.path().join(&used_name))?;

        let old = format!("{STAGING_PREFIX}old");
        let fresh = format!("{STAGING_PREFIX}zfresh");
        for name in [old.as_str(), fresh.as_str(), "photo.jpg"] {
            std::fs::write(dir.path().join(name), b"x")?;
        }
        age(&dir.path().join(&old))?;
        age(&dir.path().join("photo.jpg"))?;

        // The creation above has swept the directory, so make it due again.
        *area.sweeps.lock() = SweepSchedule::default();
        drop(area.create(&dst).await?);
        let mut left = [used_name, fresh, "photo.jpg".to_string()];
        left.sort();
        assert_eq!(names(dir.path())?, left);
        drop(used);
        Ok(())
    }

    /// Slower work that nobody notices: a sweep for every file makes a copy of many files read the folder as often.
    /// Without a later sweep, orphans that were too recent for the first one would stay until a restart.
    #[test]
    fn a_directory_is_swept_once_per_interval() {
        let mut schedule = SweepSchedule::default();
        let start = Instant::now();
        let (a, b) = (Path::new("/a"), Path::new("/b"));

        for (dir, after, due) in [
            (a, Duration::ZERO, true),
            (a, SWEEP_INTERVAL / 2, false),
            (b, SWEEP_INTERVAL / 2, true),
            (a, SWEEP_INTERVAL, true),
            (b, SWEEP_INTERVAL, false),
        ] {
            assert_eq!(schedule.take_due(dir, start + after), due, "{dir:?} after {after:?}");
        }
    }

    /// A folder that can be written to but not listed cannot be swept.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_sweep_does_not_fail_the_creation() -> TestResult {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir()?;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o300))?;
        let area = area();
        let swept = area.sweep(dir.path()).await;
        let created = area.create(&dir.path().join("photo.jpg")).await;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))?;

        assert!(swept.is_err(), "the folder cannot be listed");
        assert!(created.is_ok());
        Ok(())
    }
}
