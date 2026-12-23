use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use jiff::Timestamp;
use tokio::{
    fs::File as TokioFile,
    io::{AsyncWriteExt as _, BufWriter},
};

use crate::{
    core::nfs::rename::{RenameOutcome, rename_no_replace},
    prelude::*,
};

/// staging file の名前の接頭辞。先頭がドットであり、`includeHidden=false` の既定では listing に現れない。
pub const STAGING_PREFIX: &str = ".pxna-tmp-";

/// 孤児と見なすまでの経過時間。
pub const STAGING_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// 候補名の上限。これを超えたら `LimitExceeded` とする。
const MAX_RENAME_CANDIDATES: u32 = 10_000;

/// このプロセスが保持している生存 staging の集合。
///
/// 孤児回収は、この集合に無いものだけを対象にする。
pub type LiveStagingSet = Arc<Mutex<HashSet<PathBuf>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictPolicy {
    Fail,
    Skip,
    Overwrite,
    Rename,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Publish {
    /// `replaced` tells whether an existing entry at `dst` was replaced. Only `Overwrite` can replace one.
    Published {
        dst: String,
        replaced: bool,
    },
    Skipped,
}

/// destination と同じ directory に作られた未公開の書き込み先。
///
/// 同じ directory に置くのは、Library 内部に別 filesystem の mount があっても rename が
/// 同一 filesystem 内で完結するためである。drop で削除されるため、`publish` を通らなかった
/// 内容が destination に現れることはない。
pub struct StagingFile {
    path: PathBuf,
    dir: PathBuf,
    file: Option<BufWriter<TokioFile>>,
    len: u64,
    live: LiveStagingSet,
    published: bool,
}

impl StagingFile {
    /// The blocking task that creates the file also makes its owner and returns it.
    /// If the caller is dropped while the file is being created, the task still finishes, and the runtime drops the owner it returns,
    /// which removes the file. Opening the file and making the owner in two steps would leave a file without an owner in that case.
    pub async fn create(dir: &Path, tsid: &str, live: LiveStagingSet) -> Result<Self> {
        let path = dir.join(format!("{STAGING_PREFIX}{tsid}"));
        let dir = dir.to_path_buf();

        tokio::task::spawn_blocking(move || -> Result<Self> {
            let file = std::fs::File::options().write(true).create_new(true).open(&path)?;
            live.lock().insert(path.clone());

            Ok(Self {
                path,
                dir,
                file: Some(BufWriter::new(TokioFile::from_std(file))),
                len: 0,
                live,
                published: false,
            })
        })
        .await?
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// 追記のみ。offset 指定のランダム書き込みは持たない。
    pub async fn write_all(&mut self, buf: &[u8]) -> Result<()> {
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| Error::new(ErrorKind::UnexpectedError).with_internal_message("staging file is closed"))?;
        file.write_all(buf).await?;
        self.len += buf.len() as u64;
        Ok(())
    }

    pub async fn set_modified(&mut self, t: Timestamp) -> Result<()> {
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| Error::new(ErrorKind::UnexpectedError).with_internal_message("staging file is closed"))?;
        file.flush().await?;

        let path = self.path.clone();
        let time = SystemTime::try_from(t).map_err(|error| Error::from_error(error, ErrorKind::UnexpectedError))?;
        tokio::task::spawn_blocking(move || -> std::io::Result<()> { std::fs::File::options().write(true).open(&path)?.set_modified(time) }).await??;

        Ok(())
    }

    /// conflict policy を適用して destination へ移す唯一の経路。
    pub async fn publish(mut self, dst: &str, conflict: ConflictPolicy) -> Result<Publish> {
        let dst_path = PathBuf::from(dst);
        if dst_path.parent() != Some(self.dir.as_path()) {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message(format!("destination is outside of the staging directory: {dst}")));
        }

        self.close().await?;

        let src = self.path.clone();
        let result = StagingPublisher::apply(src, dst_path, conflict).await?;

        // rename が成功した時点で staging file は存在しない。drop による削除を止める。
        if !matches!(result, Publish::Skipped) {
            self.published = true;
        }

        Ok(result)
    }

    async fn close(&mut self) -> Result<()> {
        let Some(mut file) = self.file.take() else {
            return Ok(());
        };
        file.flush().await?;
        Ok(())
    }
}

impl Drop for StagingFile {
    fn drop(&mut self) {
        // Windows では open な handle が残っていると削除できないため、先に閉じる。
        drop(self.file.take());

        if !self.published
            && let Err(e) = std::fs::remove_file(&self.path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            warn!(path = ?self.path, error = ?e, "failed to remove staging file");
        }

        self.live.lock().remove(&self.path);
    }
}

/// conflict policy に従って staging または同一 filesystem 内の file を公開する。
pub struct StagingPublisher;

impl StagingPublisher {
    pub async fn apply(src: PathBuf, dst: PathBuf, conflict: ConflictPolicy) -> Result<Publish> {
        tokio::task::spawn_blocking(move || Self::apply_blocking(&src, &dst, conflict)).await?
    }

    fn apply_blocking(src: &Path, dst: &Path, conflict: ConflictPolicy) -> Result<Publish> {
        match conflict {
            ConflictPolicy::Fail => match rename_no_replace(src, dst)? {
                RenameOutcome::Renamed => Self::created(dst),
                RenameOutcome::AlreadyExists => Err(Error::new(ErrorKind::AlreadyExists).with_internal_message(format!("destination already exists: {}", dst.display()))),
            },
            ConflictPolicy::Skip => match rename_no_replace(src, dst)? {
                RenameOutcome::Renamed => Self::created(dst),
                RenameOutcome::AlreadyExists => Ok(Publish::Skipped),
            },
            ConflictPolicy::Overwrite => {
                // Inspect the final entry without following a link. The answer is exact only while no other writer
                // touches `dst` before the rename, which the caller must guarantee for its own writes.
                let replaced = match std::fs::symlink_metadata(dst) {
                    Ok(_) => true,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                    Err(e) => return Err(e.into()),
                };
                // 既存 destination を先に削除せず、OS の atomic replace に任せる。
                std::fs::rename(src, dst)?;
                Ok(Publish::Published {
                    dst: Self::to_string(dst)?,
                    replaced,
                })
            }
            ConflictPolicy::Rename => Self::publish_with_rename(src, dst),
        }
    }

    fn publish_with_rename(src: &Path, dst: &Path) -> Result<Publish> {
        if rename_no_replace(src, dst)? == RenameOutcome::Renamed {
            return Self::created(dst);
        }

        let dir = dst
            .parent()
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_internal_message(format!("destination has no parent: {}", dst.display())))?;
        let name = dst
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_internal_message(format!("destination has no file name: {}", dst.display())))?;

        for n in 1..=MAX_RENAME_CANDIDATES {
            let candidate = dir.join(Self::candidate_name(name, n));
            if rename_no_replace(src, &candidate)? == RenameOutcome::Renamed {
                return Self::created(&candidate);
            }
        }

        Err(Error::new(ErrorKind::LimitExceeded).with_internal_message(format!("exhausted {MAX_RENAME_CANDIDATES} rename candidates for {}", dst.display())))
    }

    /// A publication that took a vacant name.
    fn created(dst: &Path) -> Result<Publish> {
        Ok(Publish::Published {
            dst: Self::to_string(dst)?,
            replaced: false,
        })
    }

    /// `photo.jpg` から `photo (1).jpg` を作る。
    fn candidate_name(name: &str, n: u32) -> String {
        match name.rfind('.').filter(|&i| i > 0) {
            Some(i) => format!("{} ({}){}", &name[..i], n, &name[i..]),
            None => format!("{name} ({n})"),
        }
    }

    fn to_string(path: &Path) -> Result<String> {
        path.to_str()
            .map(str::to_string)
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput).with_internal_message(format!("path is not valid UTF-8: {}", path.display())))
    }
}

/// `dir` に残った孤児 staging を削除する。
///
/// このプロセスが保持している staging と、`older_than` より新しいものは対象にしない。
/// 走査は 1 directory につき 1 回であり、staging を作るたびには行わない。
pub struct StagingSweeper;

impl StagingSweeper {
    pub async fn sweep(dir: &Path, live: &LiveStagingSet, older_than: SystemTime) -> Result<u64> {
        let mut read_dir = match tokio::fs::read_dir(dir).await {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e.into()),
        };

        let mut removed = 0;
        while let Some(entry) = read_dir.next_entry().await? {
            let path = entry.path();

            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !name.starts_with(STAGING_PREFIX) {
                continue;
            }
            if live.lock().contains(&path) {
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
                Ok(()) => removed += 1,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }

        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use testresult::TestResult;

    use super::*;

    fn live() -> LiveStagingSet {
        Arc::new(Mutex::new(HashSet::new()))
    }

    async fn staged(dir: &Path, content: &[u8]) -> Result<StagingFile> {
        let mut staging = StagingFile::create(dir, "0001", live()).await?;
        staging.write_all(content).await?;
        Ok(staging)
    }

    fn published(dst: &Path, replaced: bool) -> Publish {
        Publish::Published {
            dst: dst.to_str().unwrap().to_string(),
            replaced,
        }
    }

    /// The name and the content of every file in `dir`, in name order.
    fn files(dir: &Path) -> TestResult<Vec<(String, Vec<u8>)>> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            files.push((entry.file_name().to_string_lossy().into_owned(), std::fs::read(entry.path())?));
        }
        files.sort();
        Ok(files)
    }

    fn file(name: &str, content: &[u8]) -> (String, Vec<u8>) {
        (name.to_string(), content.to_vec())
    }

    /// Data loss: publishing is how staged content reaches a file of the user.
    #[tokio::test]
    async fn a_publication_to_a_free_name_takes_it() -> TestResult {
        for policy in [ConflictPolicy::Fail, ConflictPolicy::Skip, ConflictPolicy::Overwrite, ConflictPolicy::Rename] {
            let dir = tempfile::tempdir()?;
            let dst = dir.path().join("photo.jpg");

            let staging = staged(dir.path(), b"new").await?;
            assert_eq!(staging.publish(dst.to_str().unwrap(), policy).await?, published(&dst, false), "{policy:?}");
            assert_eq!(files(dir.path())?, [file("photo.jpg", b"new")], "{policy:?}");
        }
        Ok(())
    }

    /// Data loss: only `Overwrite` may change the file that is there.
    #[tokio::test]
    async fn a_publication_onto_an_existing_file_follows_the_conflict_policy() -> TestResult {
        for (policy, expected, left) in [
            (ConflictPolicy::Fail, Err(ErrorKind::AlreadyExists), vec![file("photo.jpg", b"old")]),
            (ConflictPolicy::Skip, Ok(None), vec![file("photo.jpg", b"old")]),
            (ConflictPolicy::Overwrite, Ok(Some(("photo.jpg", true))), vec![file("photo.jpg", b"new")]),
            (
                ConflictPolicy::Rename,
                Ok(Some(("photo (1).jpg", false))),
                vec![file("photo (1).jpg", b"new"), file("photo.jpg", b"old")],
            ),
        ] {
            let dir = tempfile::tempdir()?;
            let expected = expected.map(|taken: Option<(&str, bool)>| taken.map_or(Publish::Skipped, |(name, replaced)| published(&dir.path().join(name), replaced)));
            let dst = dir.path().join("photo.jpg");
            std::fs::write(&dst, b"old")?;

            let staging = staged(dir.path(), b"new").await?;
            let outcome = staging.publish(dst.to_str().unwrap(), policy).await.map_err(|error| error.kind().clone());
            assert_eq!(outcome, expected, "{policy:?}");
            assert_eq!(files(dir.path())?, left, "{policy:?}");
        }
        Ok(())
    }

    /// Data loss: a number that is taken belongs to another file.
    #[tokio::test]
    async fn a_renamed_publication_takes_the_next_free_number() -> TestResult {
        let dir = tempfile::tempdir()?;
        let dst = dir.path().join("photo.jpg");
        std::fs::write(&dst, b"a")?;
        std::fs::write(dir.path().join("photo (1).jpg"), b"b")?;

        let staging = staged(dir.path(), b"c").await?;
        assert_eq!(
            staging.publish(dst.to_str().unwrap(), ConflictPolicy::Rename).await?,
            published(&dir.path().join("photo (2).jpg"), false)
        );
        assert_eq!(files(dir.path())?, [file("photo (1).jpg", b"b"), file("photo (2).jpg", b"c"), file("photo.jpg", b"a")]);
        Ok(())
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_overwrite_replaces_a_link_itself_and_not_its_target() -> TestResult {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join("target.jpg");
        let dst = dir.path().join("photo.jpg");
        tokio::fs::write(&target, b"target").await?;
        std::os::unix::fs::symlink(&target, &dst)?;

        let staging = staged(dir.path(), b"new").await?;
        assert_eq!(staging.publish(dst.to_str().unwrap(), ConflictPolicy::Overwrite).await?, published(&dst, true));
        assert!(!tokio::fs::symlink_metadata(&dst).await?.is_symlink(), "the link entry itself is replaced");
        assert_eq!(tokio::fs::read(&dst).await?, b"new");
        assert_eq!(tokio::fs::read(&target).await?, b"target", "the link target is untouched");
        Ok(())
    }

    #[test]
    fn a_candidate_name_numbers_the_name_before_its_extension() {
        for (name, number, candidate) in [
            ("photo.jpg", 1, "photo (1).jpg"),
            ("folder", 1, "folder (1)"),
            (".profile", 1, ".profile (1)"),
            ("archive.tar.gz", 3, "archive.tar (3).gz"),
        ] {
            assert_eq!(StagingPublisher::candidate_name(name, number), candidate, "{name}");
        }
    }

    #[tokio::test]
    async fn a_staging_file_is_beside_its_destination_until_it_is_published() -> TestResult {
        let dir = tempfile::tempdir()?;
        let dst = dir.path().join("photo.jpg");

        let staging = staged(dir.path(), b"new").await?;
        assert_eq!(staging.len(), 3);
        assert_eq!(staging.path().parent(), Some(dir.path()), "in the directory of the destination");
        assert!(staging.path().file_name().and_then(|n| n.to_str()).unwrap().starts_with(STAGING_PREFIX));
        assert!(!dst.exists(), "nothing appears at the destination before the publication");
        Ok(())
    }

    #[tokio::test]
    async fn a_dropped_staging_file_is_removed() -> TestResult {
        let dir = tempfile::tempdir()?;

        let staging = staged(dir.path(), b"new").await?;
        let staging_path = staging.path().to_path_buf();
        assert!(staging_path.exists());

        drop(staging);
        assert!(!staging_path.exists());
        Ok(())
    }

    /// Concurrency: a caller that is dropped while the file is being created must not leave the file behind.
    #[test]
    fn dropping_the_creation_of_a_staging_file_removes_it() -> TestResult {
        let dir = tempfile::tempdir()?;
        let live = live();

        // Polls the creation once, which starts the blocking open, and drops it, nearly always before the open returns.
        // Dropping the runtime waits for the blocking task, so the file must be gone by then.
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        runtime.block_on(async {
            let mut creation = std::pin::pin!(StagingFile::create(dir.path(), "dropped", live.clone()));
            let _ = futures::poll!(creation.as_mut());
        });
        drop(runtime);

        assert_eq!(std::fs::read_dir(dir.path())?.count(), 0);
        assert!(live.lock().is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn a_destination_outside_the_staging_directory_is_refused() -> TestResult {
        let dir = tempfile::tempdir()?;
        let other = dir.path().join("sub");
        tokio::fs::create_dir(&other).await?;

        let staging = staged(dir.path(), b"new").await?;
        let dst = other.join("photo.jpg");
        let error = staging.publish(dst.to_str().unwrap(), ConflictPolicy::Fail).await.unwrap_err();
        assert_eq!(*error.kind(), ErrorKind::InvalidInput);
        Ok(())
    }

    /// Data loss: the sweep deletes files in a folder of the user.
    #[tokio::test]
    async fn a_sweep_removes_only_old_orphans() -> TestResult {
        let dir = tempfile::tempdir()?;
        let live = live();
        let old_time = SystemTime::now() - STAGING_MAX_AGE - Duration::from_secs(60);
        let age = |path: &Path| std::fs::File::options().write(true).open(path)?.set_modified(old_time);

        // A staging file in use, as old as the orphan.
        let alive = StagingFile::create(dir.path(), "alive", live.clone()).await?;
        let alive_path = alive.path().to_path_buf();
        age(&alive_path)?;

        let old = dir.path().join(format!("{STAGING_PREFIX}old"));
        tokio::fs::write(&old, b"x").await?;
        age(&old)?;

        let fresh = dir.path().join(format!("{STAGING_PREFIX}fresh"));
        tokio::fs::write(&fresh, b"x").await?;

        let normal = dir.path().join("photo.jpg");
        tokio::fs::write(&normal, b"x").await?;
        age(&normal)?;

        let removed = StagingSweeper::sweep(dir.path(), &live, SystemTime::now() - STAGING_MAX_AGE).await?;
        assert_eq!(removed, 1);
        assert!(!old.exists(), "an old orphan is removed");
        assert!(fresh.exists(), "a fresh orphan stays");
        assert!(alive_path.exists(), "a staging file in use stays");
        assert!(normal.exists(), "a file that is not a staging file stays");

        drop(alive);
        Ok(())
    }
}
