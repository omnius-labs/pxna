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
    core::nfs::{ConflictPolicy, ConflictRename, Publish},
    prelude::*,
};

/// staging file の名前の接頭辞。先頭がドットであり、`includeHidden=false` の既定では listing に現れない。
pub const STAGING_PREFIX: &str = ".pxna-tmp-";

/// 孤児と見なすまでの経過時間。
pub const STAGING_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// このプロセスが保持している生存 staging の集合。
///
/// 孤児回収は、この集合に無いものだけを対象にする。
pub type LiveStagingSet = Arc<Mutex<HashSet<PathBuf>>>;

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
        let result = ConflictRename::apply(src, dst_path, conflict).await?;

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
}
