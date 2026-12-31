use std::{path::Path, sync::Arc};

use tokio::sync::mpsc;

use crate::prelude::*;
use health::{BROKEN_MARKER_NAME, Health};
use repo::{ArchiveContents, FolderChildren, NameRepo};
use writer::{Change, NameWriter};

use super::{EntryKind, EntryKinds, NameFilter};

mod health;
mod repo;
mod writer;

/// What an Entry outside archives is, as far as the name index tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameKind {
    Folder,
    File,
    Archive,
    Image,
    Video,
}

impl NameKind {
    fn code(self) -> i64 {
        match self {
            Self::Folder => 0,
            Self::File => 1,
            Self::Archive => 2,
            Self::Image => 3,
            Self::Video => 4,
        }
    }

    /// Whether the index holds Entries under an Entry of this kind: a folder, and an archive, which is read like one.
    fn has_contents(self) -> bool {
        matches!(self, Self::Folder | Self::Archive)
    }

    /// What the index holds for an Entry of this kind: a symbolic link is held as a file, so it is the index's file.
    fn of(kind: EntryKind) -> Self {
        match kind {
            EntryKind::Folder => Self::Folder,
            EntryKind::Archive => Self::Archive,
            EntryKind::Image => Self::Image,
            EntryKind::Video => Self::Video,
            EntryKind::Other => Self::File,
        }
    }

    fn from_code(code: i64) -> Self {
        match code {
            0 => Self::Folder,
            2 => Self::Archive,
            3 => Self::Image,
            4 => Self::Video,
            _ => Self::File,
        }
    }
}

/// One direct child of a folder, as aggregation enumerated it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NameRow {
    pub name: String,
    pub kind: NameKind,
}

impl NameRow {
    pub fn new(name: &str, kind: NameKind) -> Self {
        Self { name: name.to_string(), kind }
    }

    /// The normalized name, or `None` when it equals the name.
    fn normalized(&self) -> (String, Option<String>) {
        let normalized = NameFilter::normalize(&self.name);
        let stored = (normalized != self.name).then(|| normalized.clone());
        (normalized, stored)
    }
}

/// What to look for under a folder of a Library.
pub struct NameQuery {
    pub library: String,
    /// The folder to search under, as a Library-relative path. The folder itself is not a match.
    pub location: String,
    /// Normalized terms. An Entry matches when its normalized name contains all of them.
    pub terms: Vec<String>,
    /// The kinds to return. Rating and tag conditions keep only images and videos, which are the only Entries that can have them, and the caller narrows the kinds to those.
    pub kinds: EntryKinds,
    /// Whether the Entries inside archives, nested archives included, are returned.
    pub inside_archives: bool,
}

/// The matches of a search, handed over in batches while the query runs.
///
/// The query runs in a task of its own and stops as soon as the cursor is dropped, such as when every request waiting for the listing has gone.
pub struct NameCursor {
    receiver: mpsc::Receiver<Result<Vec<NameHit>>>,
    task: tokio::task::JoinHandle<()>,
    health: Arc<Health>,
}

impl NameCursor {
    /// The next batch of matches, or `None` once there are no more. An error means the index cannot answer, and then what came before is not to be used.
    pub async fn next(&mut self) -> Result<Option<Vec<NameHit>>> {
        let received = self.receiver.recv().await;
        match received {
            Some(Ok(batch)) if !self.health.is_disabled() => Ok(Some(batch)),
            Some(Ok(_)) => Err(Error::new(ErrorKind::Cancelled).with_message("the name index stopped while it was searched")),
            Some(Err(error)) => {
                self.health.settle::<()>(Err(Error::new(ErrorKind::IoError).with_message(format!("{error:?}"))));
                Err(Error::new(ErrorKind::IoError).with_message("the name index failed while it was searched"))
            }
            None if self.health.is_disabled() => Err(Error::new(ErrorKind::Cancelled).with_message("the name index stopped while it was searched")),
            None => Ok(None),
        }
    }
}

impl Drop for NameCursor {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// An Entry that a query found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameHit {
    /// The Library-relative path.
    pub path: String,
    pub kind: NameKind,
}

/// A Library-relative path split into the folder it is in and its own name.
struct EntryPath;

impl EntryPath {
    /// `/a/b` becomes `/a/b`, `a/b/` becomes `/a/b`, and the root is `/`.
    fn clean(path: &str) -> String {
        let trimmed = path.trim_matches('/');
        format!("/{trimmed}")
    }

    /// The folder and the name of an Entry. The root has no parent.
    fn split(path: &str) -> Option<(String, String)> {
        let clean = Self::clean(path);
        let (parent, name) = clean.rsplit_once('/')?;
        if name.is_empty() {
            return None;
        }
        Some((if parent.is_empty() { "/".to_string() } else { parent.to_string() }, name.to_string()))
    }

    /// Whether a segment of the path starts with `.`, which aggregation does not list or descend into.
    fn is_hidden(path: &str) -> bool {
        path.split('/').any(|segment| segment.starts_with('.'))
    }

    fn join(parent: &str, name: &str) -> String {
        if parent == "/" { format!("/{name}") } else { format!("{parent}/{name}") }
    }
}

/// The index of the names of every Entry outside archives, one SQLite file under the listing state directory.
///
/// It is derived state. Any error while running makes the process stop using it, and the next startup discards the file.
///
/// Changes go through one writer task in the order they are made. Aggregation does not wait for its folders to be written, which lets
/// the writer batch them and lets writing overlap with walking, while the daemon's own changes and the end of a scan wait for theirs.
pub struct NameIndex {
    /// The open file with its writer, or none when it could not be opened.
    opened: Option<OpenedIndex>,
    health: Arc<Health>,
}

struct OpenedIndex {
    repo: NameRepo,
    writer: NameWriter,
}

impl NameIndex {
    /// An index that holds nothing and is never usable, for when the file cannot be opened.
    pub fn disabled() -> Self {
        Self {
            opened: None,
            health: Arc::new(Health::disabled()),
        }
    }

    /// Opens the file under `dir`. A file that is corrupt, of another format, or marked broken is discarded first.
    /// If it still cannot be opened, the returned index is disabled so that everything else can start.
    pub(crate) async fn open(dir: &Path) -> Self {
        let repo = match Self::open_repo(dir).await {
            Ok(repo) => repo,
            Err(error) => {
                warn!(?error, "name index unavailable; searching by walking");
                return Self::disabled();
            }
        };
        let health = Arc::new(Health::unchecked(dir.to_path_buf()));
        let writer = NameWriter::start(repo.clone(), health.clone());
        // Reading every page of a large file takes a while, so the file is checked in the background and the index answers nothing until it
        // has passed. A file that fails stops the index for the process, and the next startup discards it.
        let (checked, checker) = (repo.clone(), health.clone());
        tokio::spawn(async move { checker.finish_check(checked.check_integrity().await) });
        Self {
            opened: Some(OpenedIndex { repo, writer }),
            health,
        }
    }

    async fn open_repo(dir: &Path) -> Result<NameRepo> {
        tokio::fs::create_dir_all(dir).await?;
        if dir.join(BROKEN_MARKER_NAME).exists() {
            warn!("name index was marked broken; discarding it");
            Self::discard(dir).await;
        }
        match NameRepo::open(dir).await {
            Ok(repo) => Ok(repo),
            Err(error) => {
                warn!(?error, "name index is corrupt or of another format; discarding it");
                Self::discard(dir).await;
                NameRepo::open(dir).await
            }
        }
    }

    async fn discard(dir: &Path) {
        NameRepo::delete_file(dir).await;
        let _ = tokio::fs::remove_file(dir.join(BROKEN_MARKER_NAME)).await;
    }

    /// The tables, unless the index cannot answer.
    fn live(&self) -> Option<&NameRepo> {
        self.opened.as_ref().filter(|_| self.is_serving()).map(|opened| &opened.repo)
    }

    /// Queues a change and returns without waiting for it to be applied.
    async fn queue(&self, change: Change) {
        if let Some(opened) = &self.opened {
            opened.writer.queue(change).await;
        }
    }

    /// Queues a change and waits until it has been applied.
    async fn apply(&self, change: Change) {
        if let Some(opened) = &self.opened {
            opened.writer.apply(change).await;
        }
    }

    // ---- State ----

    /// Whether the index can answer: it has passed its integrity check and has not failed since.
    pub fn is_serving(&self) -> bool {
        self.health.is_serving()
    }

    /// Whether a full aggregation of the Library has finished with this index once, and the index has not failed since.
    pub async fn is_usable(&self, library: &str) -> bool {
        let Some(repo) = self.live() else {
            return false;
        };
        self.health.settle_read(repo.is_usable(library).await).unwrap_or(false)
    }

    /// Like `is_usable`, but waits for the integrity check that startup began, so that a Library is not taken for unaggregated only because the file
    /// has not been checked yet.
    pub async fn is_usable_checked(&self, library: &str) -> bool {
        self.health.wait_checked().await;
        self.is_usable(library).await
    }

    /// Records that a full aggregation of `generation` has finished, so the Library's index can answer.
    pub(crate) async fn mark_usable(&self, library: &str, generation: i64) {
        self.apply(Change::Usable {
            library: library.to_string(),
            generation,
        })
        .await;
    }

    // ---- Reading ----

    /// Starts a search of the Entries under `query.location`. `None` means the index cannot answer.
    pub fn search(&self, query: NameQuery) -> Option<NameCursor> {
        let repo = self.live()?.clone();
        let (sender, receiver) = mpsc::channel(2);
        let task = tokio::spawn(async move {
            if let Err(error) = repo.search(&query, &sender).await {
                let _ = sender.send(Err(error)).await;
            }
        });
        Some(NameCursor {
            receiver,
            task,
            health: self.health.clone(),
        })
    }

    /// Of `paths`, those the index holds as one of `kinds`, outside archives unless `inside_archives`, whose names contain all the terms.
    pub async fn lookup(&self, library: &str, paths: &[String], terms: &[String], kinds: EntryKinds, inside_archives: bool) -> Option<Vec<NameHit>> {
        let found = self.live()?.lookup(library, paths, terms, kinds, inside_archives).await;
        self.health.settle_read(found)
    }

    /// The `ArchiveIdentity` the index holds the insides of the archive at `path` for, if any.
    pub(crate) async fn archive_identity(&self, library: &str, path: &str) -> Option<String> {
        let found = self.live()?.archive_identity(library, &EntryPath::clean(path)).await;
        self.health.settle_read(found).flatten()
    }

    // ---- Writing ----

    /// Records the direct children that aggregation enumerated in the folder `parent`, stamping them with `generation`.
    ///
    /// Children missing from `children` are not deleted here: a later `sweep` deletes what no aggregation saw,
    /// so an Entry that appeared after this folder was enumerated is not lost.
    /// This returns when the change is queued; `sweep` waits for it to be applied.
    pub(crate) async fn replace_children(&self, library: &str, parent: &str, children: &[NameRow], generation: i64) {
        self.queue(Change::Children(FolderChildren {
            library: library.to_string(),
            parent: EntryPath::clean(parent),
            rows: children.to_vec(),
            generation,
        }))
        .await;
    }

    /// Records that a full aggregation of `generation` begins. A generation that is not above the last one means the aggregation records
    /// restarted, such as when only the timeline index was recreated, so the rows are no longer comparable with it. They are deleted and the
    /// Library is not usable until this aggregation finishes.
    pub(crate) async fn begin_scan(&self, library: &str, generation: i64) {
        self.apply(Change::Begin {
            library: library.to_string(),
            generation,
        })
        .await;
    }

    /// Records one Entry, such as the start of a range aggregation, with the folders above it.
    pub(crate) async fn upsert(&self, library: &str, path: &str, kind: NameKind, generation: i64) {
        self.apply(Change::Entry {
            library: library.to_string(),
            path: EntryPath::clean(path),
            kind,
            generation,
        })
        .await;
    }

    /// Stamps the Entries under the folder with `generation` without enumerating it, for a folder aggregation could not read
    /// and for an archive it skips because its record is unchanged, so that the sweep does not delete what is probably still there.
    pub(crate) async fn keep(&self, library: &str, folder: &str, generation: i64) {
        self.apply(Change::Keep {
            library: library.to_string(),
            folder: EntryPath::clean(folder),
            generation,
        })
        .await;
    }

    /// Deletes, in the scanned range, the Entries and folders that no aggregation of `generation` or later has seen.
    pub(crate) async fn sweep(&self, library: &str, scope: &str, generation: i64) {
        self.apply(Change::Sweep {
            library: library.to_string(),
            scope: EntryPath::clean(scope),
            generation,
        })
        .await;
    }

    /// Deletes the Entry at `path` and everything under it. It returns after the deletion.
    pub(crate) async fn remove(&self, library: &str, path: &str) {
        self.apply(Change::Remove {
            library: library.to_string(),
            path: EntryPath::clean(path),
        })
        .await;
    }

    /// Moves the Entry at `src`, with everything under it, to `dst`. What was at `dst` is deleted first. It returns after the move.
    /// An Entry the index does not hold is left to the range aggregation of the destination, and a Library's root is not moved.
    pub(crate) async fn rename(&self, library: &str, src: &str, dst: &str) {
        self.apply(Change::Rename {
            library: library.to_string(),
            src: EntryPath::clean(src),
            dst: EntryPath::clean(dst),
        })
        .await;
    }

    /// Replaces everything the index holds under the archive at `path` with `folders`, each a Library-relative folder path under the archive
    /// (the archive's own path for its direct children) with its direct children, and sets the archive's record to `identity`, in one transaction.
    /// The archive's own folder row exists afterwards even when `folders` is empty, as for an archive that cannot be opened.
    /// This returns after the change is applied.
    pub(crate) async fn replace_archive(&self, library: &str, path: &str, identity: &str, folders: &[(String, Vec<NameRow>)], generation: i64) {
        self.apply(Change::Archive(ArchiveContents {
            library: library.to_string(),
            path: EntryPath::clean(path),
            identity: identity.to_string(),
            folders: folders.iter().map(|(folder, rows)| (EntryPath::clean(folder), rows.clone())).collect(),
            generation,
        }))
        .await;
    }

    /// Updates the record of the archive at `path` to `identity` when a record exists at that path, as after a rename,
    /// and does nothing when none exists, so that an archive whose insides the index does not hold is still read.
    pub(crate) async fn set_archive_identity(&self, library: &str, path: &str, identity: &str) {
        self.apply(Change::ArchiveIdentity {
            library: library.to_string(),
            path: EntryPath::clean(path),
            identity: identity.to_string(),
        })
        .await;
    }

    /// Removes the record of the archive at `path`, leaving its rows, so the next aggregation reads it again.
    pub(crate) async fn forget_archive(&self, library: &str, path: &str) {
        self.apply(Change::ForgetArchive {
            library: library.to_string(),
            path: EntryPath::clean(path),
        })
        .await;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use sqlx::{Row as _, SqlitePool};
    use testresult::TestResult;

    use super::{
        repo::{DATABASE_FILE_NAME, SEARCH_BATCH},
        *,
    };

    /// Turns a wait that would never end into a failure of the test.
    const HANG: std::time::Duration = std::time::Duration::from_secs(30);
    const LIB: &str = "photos";

    fn files(names: &[&str]) -> Vec<NameRow> {
        names.iter().map(|name| NameRow::new(name, NameKind::File)).collect()
    }

    fn folders(names: &[&str]) -> Vec<NameRow> {
        names.iter().map(|name| NameRow::new(name, NameKind::Folder)).collect()
    }

    async fn open(dir: &tempfile::TempDir) -> NameIndex {
        let index = NameIndex::open(&dir.path().join("listing")).await;
        // The index answers only after its integrity check.
        tokio::time::timeout(HANG, index.is_usable_checked(LIB)).await.expect("the check ends");
        index
    }

    fn pool(index: &NameIndex) -> &SqlitePool {
        &index.opened.as_ref().expect("the index is open").repo.db
    }

    /// Waits until the changes queued so far are applied. Removing from a Library that the index does not know changes nothing.
    async fn wait_written(index: &NameIndex) {
        tokio::time::timeout(HANG, index.remove("unknown", "/nothing")).await.expect("the writer goes on");
    }

    /// Every Entry of the Library as `path:kind`, without the root.
    async fn held(index: &NameIndex, library: &str) -> TestResult<BTreeSet<String>> {
        wait_written(index).await;
        let rows = sqlx::query("SELECT f.path AS folder, e.name AS name, e.kind AS kind FROM name_entries e JOIN name_folders f ON e.parent_id = f.id WHERE f.library_id = ?")
            .bind(library)
            .fetch_all(pool(index))
            .await?;
        Ok(rows
            .iter()
            .map(|row| {
                let path = EntryPath::join(&row.get::<String, _>("folder"), &row.get::<String, _>("name"));
                format!("{path}:{}", row.get::<i64, _>("kind"))
            })
            .collect())
    }

    async fn matches(index: &NameIndex, term: &str) -> TestResult<Vec<String>> {
        wait_written(index).await;
        let rows = sqlx::query(
            "SELECT f.path AS folder, e.name AS name FROM name_fts t JOIN name_entries e ON e.id = t.rowid JOIN name_folders f ON f.id = e.parent_id WHERE name_fts MATCH ? ORDER BY e.id",
        )
        .bind(format!("\"{term}\""))
        .fetch_all(pool(index))
        .await?;
        Ok(rows
            .iter()
            .map(|row| {
                let folder: String = row.get("folder");
                let name: String = row.get("name");
                EntryPath::join(&folder, &name)
            })
            .collect())
    }

    async fn count(index: &NameIndex, table: &str) -> TestResult<i64> {
        wait_written(index).await;
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
            .fetch_one(pool(index))
            .await?)
    }

    /// The trigram table has a row for exactly each Entry, and none for a Library's root.
    async fn assert_consistent(index: &NameIndex) -> TestResult {
        let entries: i64 = sqlx::query_scalar("SELECT count(*) FROM name_entries WHERE parent_id <> 0").fetch_one(pool(index)).await?;
        assert_eq!(count(index, "name_fts_docsize").await?, entries);
        let orphans: i64 = sqlx::query_scalar("SELECT count(*) FROM name_entries e WHERE e.parent_id <> 0 AND NOT EXISTS (SELECT 1 FROM name_folders f WHERE f.id = e.parent_id)")
            .fetch_one(pool(index))
            .await?;
        assert_eq!(orphans, 0, "every Entry is in a known folder");
        Ok(())
    }

    fn set(entries: &[&str]) -> BTreeSet<String> {
        entries.iter().map(|entry| entry.to_string()).collect()
    }

    /// Concurrency: searches go on while an aggregation rewrites the index.
    #[tokio::test]
    async fn a_rewrite_keeps_what_it_does_not_list_until_the_sweep() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &[files(&["keep.txt", "gone.txt"]), folders(&["old"])].concat(), 1).await;
        index.replace_children(LIB, "/old", &files(&["inside.txt"]), 1).await;
        // The next full aggregation sees only `keep.txt`; an Entry that appeared meanwhile was stamped with the new generation.
        index.replace_children(LIB, "/", &files(&["keep.txt"]), 2).await;
        index.upsert(LIB, "/new.txt", NameKind::File, 2).await;
        assert_eq!(held(&index, LIB).await?.len(), 5, "nothing is deleted before the sweep");
        index.sweep(LIB, "/", 2).await;
        assert_eq!(held(&index, LIB).await?, set(&["/keep.txt:1", "/new.txt:1"]));
        assert_consistent(&index).await
    }

    /// Concurrency: a range aggregation and a full one write the same rows.
    #[tokio::test]
    async fn an_older_generation_does_not_lower_a_stamp() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &files(&["a.txt"]), 5).await;
        // A range aggregation that read its generation before a full aggregation began writes with the older one.
        index.replace_children(LIB, "/", &files(&["a.txt"]), 3).await;
        index.upsert(LIB, "/a.txt", NameKind::File, 4).await;
        index.sweep(LIB, "/", 5).await;
        assert_eq!(held(&index, LIB).await?, set(&["/a.txt:1"]));
        Ok(())
    }

    #[tokio::test]
    async fn a_scoped_sweep_stays_inside_its_scope() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &folders(&["a", "ab"]), 1).await;
        index.replace_children(LIB, "/a", &files(&["x.txt", "y.txt"]), 1).await;
        index.replace_children(LIB, "/ab", &files(&["z.txt"]), 1).await;
        index.replace_children(LIB, "/a", &files(&["x.txt"]), 2).await;
        index.sweep(LIB, "/a", 2).await;
        assert_eq!(held(&index, LIB).await?, set(&["/a:0", "/ab:0", "/a/x.txt:1", "/ab/z.txt:1"]));
        Ok(())
    }

    #[tokio::test]
    async fn a_swept_folder_takes_everything_under_it() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &folders(&["gone", "stay"]), 1).await;
        index.replace_children(LIB, "/gone", &[folders(&["deep"]), files(&["a.txt"])].concat(), 1).await;
        index.replace_children(LIB, "/gone/deep", &files(&["b.txt"]), 1).await;
        // Something under the vanished folder was stamped by a range aggregation of the new generation.
        index.upsert(LIB, "/gone/deep/b.txt", NameKind::File, 2).await;
        index.replace_children(LIB, "/", &folders(&["stay"]), 2).await;
        index.sweep(LIB, "/", 2).await;
        assert_eq!(held(&index, LIB).await?, set(&["/stay:0"]));
        assert_eq!(count(&index, "name_folders").await?, 2, "the root and /stay");
        assert_consistent(&index).await
    }

    #[tokio::test]
    async fn keep_protects_a_folder_that_could_not_be_read() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &folders(&["locked"]), 1).await;
        index.replace_children(LIB, "/locked", &files(&["a.txt"]), 1).await;
        index.replace_children(LIB, "/", &folders(&["locked"]), 2).await;
        index.keep(LIB, "/locked", 2).await;
        index.sweep(LIB, "/", 2).await;
        assert_eq!(held(&index, LIB).await?, set(&["/locked:0", "/locked/a.txt:1"]));
        Ok(())
    }

    #[tokio::test]
    async fn remove_deletes_the_path_and_everything_under_it_but_not_a_sibling_with_the_same_prefix() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &[folders(&["a", "ab"]), files(&["a.txt"])].concat(), 1).await;
        index.replace_children(LIB, "/a", &[folders(&["sub"]), files(&["x.txt"])].concat(), 1).await;
        index.replace_children(LIB, "/a/sub", &files(&["y.txt"]), 1).await;
        index.replace_children(LIB, "/ab", &files(&["z.txt"]), 1).await;
        index.remove(LIB, "/a").await;
        assert_eq!(held(&index, LIB).await?, set(&["/ab:0", "/a.txt:1", "/ab/z.txt:1"]));
        assert!(matches(&index, "x.txt").await?.is_empty());
        index.remove(LIB, "/a.txt").await;
        index.remove(LIB, "/missing").await;
        assert_eq!(held(&index, LIB).await?, set(&["/ab:0", "/ab/z.txt:1"]));
        assert_consistent(&index).await
    }

    #[tokio::test]
    async fn rename_moves_an_entry_and_the_paths_under_it() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &[folders(&["a", "ab", "dest"])].concat(), 1).await;
        index.replace_children(LIB, "/a", &[folders(&["sub"]), files(&["Old.txt"])].concat(), 1).await;
        index.replace_children(LIB, "/a/sub", &files(&["deep.txt"]), 1).await;
        index.replace_children(LIB, "/ab", &files(&["z.txt"]), 1).await;

        index.rename(LIB, "/a", "/dest/moved").await;
        assert_eq!(
            held(&index, LIB).await?,
            set(&[
                "/ab:0",
                "/dest:0",
                "/ab/z.txt:1",
                "/dest/moved:0",
                "/dest/moved/sub:0",
                "/dest/moved/Old.txt:1",
                "/dest/moved/sub/deep.txt:1"
            ])
        );
        assert_eq!(matches(&index, "deep").await?, vec!["/dest/moved/sub/deep.txt"]);

        index.rename(LIB, "/dest/moved/Old.txt", "/dest/New Name.txt").await;
        assert_eq!(matches(&index, "new name").await?, vec!["/dest/New Name.txt"]);
        assert!(matches(&index, "old.txt").await?.is_empty(), "the old name leaves the trigram table");
        assert_consistent(&index).await
    }

    #[tokio::test]
    async fn rename_of_an_entry_the_index_does_not_hold_changes_nothing() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &files(&["a.txt"]), 1).await;
        index.mark_usable(LIB, 1).await;
        index.rename(LIB, "/missing", "/b.txt").await;
        index.rename(LIB, "/", "/b").await;
        index.rename(LIB, "/a.txt", "/").await;
        assert_eq!(held(&index, LIB).await?, set(&["/a.txt:1"]));
        assert!(index.is_usable(LIB).await, "an impossible rename does not stop the index");
        Ok(())
    }

    #[tokio::test]
    async fn a_file_replaced_by_a_folder_and_back_changes_kind() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &files(&["thing"]), 1).await;
        index.replace_children(LIB, "/", &folders(&["thing"]), 2).await;
        index.replace_children(LIB, "/thing", &files(&["inside.txt"]), 2).await;
        assert_eq!(held(&index, LIB).await?, set(&["/thing:0", "/thing/inside.txt:1"]));
        index.replace_children(LIB, "/", &files(&["thing"]), 3).await;
        assert_eq!(held(&index, LIB).await?, set(&["/thing:1"]), "what was inside the folder is gone with it");
        assert_consistent(&index).await
    }

    #[tokio::test]
    async fn libraries_are_kept_apart() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children("one", "/", &files(&["a.txt"]), 1).await;
        index.replace_children("two", "/", &files(&["a.txt"]), 1).await;
        index.remove("one", "/").await;
        assert!(held(&index, "one").await?.is_empty());
        assert_eq!(held(&index, "two").await?, set(&["/a.txt:1"]));
        index.replace_children("two", "/", &files(&["b.txt"]), 2).await;
        index.sweep("one", "/", 9).await;
        assert_eq!(held(&index, "two").await?.len(), 2);
        assert_consistent(&index).await
    }

    /// Compatibility: a later run of the program reads what an earlier one stored.
    #[tokio::test]
    async fn usability_is_recorded_per_library_and_survives_a_restart() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        assert!(!index.is_usable(LIB).await);
        index.mark_usable(LIB, 3).await;
        assert!(index.is_usable(LIB).await);
        assert!(!index.is_usable("other").await);
        pool(&index).close().await;
        let reopened = open(&dir).await;
        assert!(reopened.is_usable(LIB).await);
        Ok(())
    }

    /// Data corruption: a damaged file must not reach a listing.
    #[tokio::test]
    async fn a_corrupt_file_is_discarded_and_the_next_aggregation_rebuilds_it() -> TestResult {
        let dir = tempfile::tempdir()?;
        let listing = dir.path().join("listing");
        tokio::fs::create_dir_all(&listing).await?;
        let auth = dir.path().join("pxna.db");
        tokio::fs::write(&auth, b"authentication").await?;
        tokio::fs::write(listing.join(DATABASE_FILE_NAME), b"this is not a sqlite file at all, just text".repeat(64)).await?;
        let index = open(&dir).await;
        assert!(!index.is_usable(LIB).await);
        index.replace_children(LIB, "/", &files(&["a.txt"]), 1).await;
        assert_eq!(held(&index, LIB).await?, set(&["/a.txt:1"]));
        assert_eq!(tokio::fs::read(&auth).await?, b"authentication");
        Ok(())
    }

    /// The paths of the folder rows that are an archive or inside one.
    async fn marked(index: &NameIndex, library: &str) -> TestResult<BTreeSet<String>> {
        wait_written(index).await;
        let paths: Vec<String> = sqlx::query_scalar("SELECT path FROM name_folders WHERE library_id = ? AND archive = 1")
            .bind(library)
            .fetch_all(pool(index))
            .await?;
        Ok(paths.into_iter().collect())
    }

    fn archives(names: &[&str]) -> Vec<NameRow> {
        names.iter().map(|name| NameRow::new(name, NameKind::Archive)).collect()
    }

    /// An archive with a folder, a file, and a nested archive, each with what is inside it.
    fn pack_contents() -> Vec<(String, Vec<NameRow>)> {
        vec![
            ("/pack.zip".to_string(), [folders(&["dir"]), files(&["a.txt"]), archives(&["inner.zip"])].concat()),
            ("/pack.zip/dir".to_string(), files(&["b.txt"])),
            ("/pack.zip/inner.zip".to_string(), files(&["c.txt"])),
        ]
    }

    /// Compatibility: the file of an earlier version of the program, or of another format.
    #[tokio::test]
    async fn a_file_of_another_format_is_discarded_and_a_file_of_format_2_is_created() -> TestResult {
        for other in [1, 99] {
            let dir = tempfile::tempdir()?;
            let index = open(&dir).await;
            index.replace_children(LIB, "/", &files(&["a.txt"]), 1).await;
            index.mark_usable(LIB, 1).await;
            wait_written(&index).await;
            let version: i64 = sqlx::query_scalar("PRAGMA user_version").fetch_one(pool(&index)).await?;
            assert_eq!(version, 2);
            sqlx::query(sqlx::AssertSqlSafe(format!("PRAGMA user_version = {other}"))).execute(pool(&index)).await?;
            pool(&index).close().await;

            let reopened = open(&dir).await;
            assert!(!reopened.is_usable(LIB).await, "what a file of format {other} held is gone");
            assert!(held(&reopened, LIB).await?.is_empty(), "format {other}");
            let version: i64 = sqlx::query_scalar("PRAGMA user_version").fetch_one(pool(&reopened)).await?;
            assert_eq!(version, 2, "format {other}");
            // The new file has the mark and the record.
            sqlx::query("SELECT archive FROM name_folders LIMIT 1").fetch_optional(pool(&reopened)).await?;
            sqlx::query("SELECT library_id, path, identity FROM name_archives LIMIT 1")
                .fetch_optional(pool(&reopened))
                .await?;
        }
        Ok(())
    }

    /// A Library with a folder, an archive that holds a folder, an image, and a nested archive, and the same kinds outside archives.
    async fn library_with_archives(index: &NameIndex) {
        index
            .replace_children(
                LIB,
                "/",
                &[
                    folders(&["plain"]),
                    archives(&["pack.zip"]),
                    files(&["top.txt"]),
                    vec![NameRow::new("top.png", NameKind::Image), NameRow::new("top.mp4", NameKind::Video)],
                ]
                .concat(),
                1,
            )
            .await;
        index.replace_children(LIB, "/plain", &files(&["p.txt"]), 1).await;
        let contents = vec![
            (
                "/pack.zip".to_string(),
                [folders(&["dir"]), files(&["a.txt"]), archives(&["inner.zip"]), vec![NameRow::new("a.png", NameKind::Image)]].concat(),
            ),
            ("/pack.zip/dir".to_string(), [files(&["b.txt"]), vec![NameRow::new("b.mp4", NameKind::Video)]].concat()),
            ("/pack.zip/inner.zip".to_string(), vec![NameRow::new("c.png", NameKind::Image)]),
        ];
        index.replace_archive(LIB, "/pack.zip", "id-1", &contents, 1).await;
        index.mark_usable(LIB, 1).await;
    }

    async fn searched(index: &NameIndex, location: &str, terms: &[&str], kinds: EntryKinds, inside_archives: bool) -> TestResult<BTreeSet<String>> {
        wait_written(index).await;
        let mut cursor = index
            .search(NameQuery {
                library: LIB.to_string(),
                location: location.to_string(),
                terms: terms.iter().map(|term| term.to_string()).collect(),
                kinds,
                inside_archives,
            })
            .expect("the index can search");
        let mut found = BTreeSet::new();
        while let Some(batch) = cursor.next().await? {
            found.extend(batch.into_iter().map(|hit| hit.path));
        }
        Ok(found)
    }

    async fn looked_up(index: &NameIndex, paths: &[&str], terms: &[&str], kinds: EntryKinds, inside_archives: bool) -> TestResult<BTreeSet<String>> {
        let paths = paths.iter().map(|path| path.to_string()).collect::<Vec<_>>();
        let terms = terms.iter().map(|term| term.to_string()).collect::<Vec<_>>();
        let hits = index.lookup(LIB, &paths, &terms, kinds, inside_archives).await.expect("the index can answer");
        Ok(hits.into_iter().map(|hit| hit.path).collect())
    }

    #[tokio::test]
    async fn a_search_returns_only_the_kinds_asked_for() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        library_with_archives(&index).await;
        let kinds = |kinds: &[EntryKind]| EntryKinds::of(kinds.iter().copied());

        assert_eq!(searched(&index, "/", &[], kinds(&[EntryKind::Folder]), true).await?, set(&["/plain", "/pack.zip/dir"]));
        assert_eq!(searched(&index, "/", &[], kinds(&[EntryKind::Folder]), false).await?, set(&["/plain"]));
        assert_eq!(
            searched(&index, "/", &[], kinds(&[EntryKind::Archive]), true).await?,
            set(&["/pack.zip", "/pack.zip/inner.zip"])
        );
        assert_eq!(searched(&index, "/", &[], kinds(&[EntryKind::Archive]), false).await?, set(&["/pack.zip"]));
        assert_eq!(
            searched(&index, "/", &[], kinds(&[EntryKind::Image, EntryKind::Video]), true).await?,
            set(&["/top.png", "/top.mp4", "/pack.zip/a.png", "/pack.zip/dir/b.mp4", "/pack.zip/inner.zip/c.png"])
        );
        assert_eq!(searched(&index, "/", &[], kinds(&[EntryKind::Video]), false).await?, set(&["/top.mp4"]));
        assert_eq!(
            searched(&index, "/", &[], kinds(&[EntryKind::Other]), true).await?,
            set(&["/top.txt", "/plain/p.txt", "/pack.zip/a.txt", "/pack.zip/dir/b.txt"])
        );
        assert_eq!(
            searched(&index, "/", &["txt"], kinds(&[EntryKind::Other, EntryKind::Folder]), false).await?,
            set(&["/top.txt", "/plain/p.txt"])
        );
        assert!(searched(&index, "/", &[], EntryKinds::default(), true).await?.is_empty(), "no kind is no match");
        Ok(())
    }

    #[tokio::test]
    async fn a_lookup_by_path_takes_the_kinds_and_the_insides_into_account() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        library_with_archives(&index).await;
        let paths = [
            "/top.png",
            "/top.txt",
            "/pack.zip/a.png",
            "/pack.zip/dir/b.mp4",
            "/pack.zip/inner.zip/c.png",
            "/missing.png",
        ];

        assert_eq!(looked_up(&index, &paths, &[], EntryKinds::media(), false).await?, set(&["/top.png"]));
        assert_eq!(
            looked_up(&index, &paths, &[], EntryKinds::media(), true).await?,
            set(&["/top.png", "/pack.zip/a.png", "/pack.zip/dir/b.mp4", "/pack.zip/inner.zip/c.png"])
        );
        assert_eq!(
            looked_up(&index, &paths, &[], EntryKinds::of([EntryKind::Video]), true).await?,
            set(&["/pack.zip/dir/b.mp4"])
        );
        assert_eq!(
            looked_up(&index, &paths, &["png"], EntryKinds::media(), true).await?,
            set(&["/top.png", "/pack.zip/a.png", "/pack.zip/inner.zip/c.png"])
        );
        assert_eq!(looked_up(&index, &paths, &[], EntryKinds::all(), false).await?, set(&["/top.png", "/top.txt"]));
        assert!(looked_up(&index, &paths, &[], EntryKinds::default(), true).await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn an_archive_keeps_its_kind_and_has_a_folder_row() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index
            .replace_children(LIB, "/", &[archives(&["a.zip"]), folders(&["plain"]), files(&["f.txt"])].concat(), 1)
            .await;
        assert_eq!(held(&index, LIB).await?, set(&["/a.zip:2", "/plain:0", "/f.txt:1"]), "an archive keeps its kind");
        assert_eq!(marked(&index, LIB).await?, set(&["/a.zip"]), "only the archive's folder row is marked");
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM name_folders WHERE library_id = ? AND path = '/a.zip'")
            .bind(LIB)
            .fetch_one(pool(&index))
            .await?;
        assert_eq!(rows, 1);

        // Entries written under the archive's path find the archive as the folder it is, and are marked as it is.
        index.replace_children(LIB, "/a.zip/x/y", &[files(&["z.txt"]), archives(&["n.zip"])].concat(), 1).await;
        assert_eq!(
            held(&index, LIB).await?,
            set(&["/a.zip:2", "/plain:0", "/f.txt:1", "/a.zip/x:0", "/a.zip/x/y:0", "/a.zip/x/y/z.txt:1", "/a.zip/x/y/n.zip:2"])
        );
        assert_eq!(marked(&index, LIB).await?, set(&["/a.zip", "/a.zip/x", "/a.zip/x/y", "/a.zip/x/y/n.zip"]));

        // A file that becomes an archive, and a folder that becomes one, gain the mark; an archive that becomes a folder at the same path
        // keeps its folder row but loses the mark.
        index.replace_children(LIB, "/", &[archives(&["f.txt", "plain"])].concat(), 2).await;
        assert_eq!(
            marked(&index, LIB).await?,
            set(&["/a.zip", "/a.zip/x", "/a.zip/x/y", "/a.zip/x/y/n.zip", "/f.txt", "/plain"])
        );
        index.replace_children(LIB, "/", &folders(&["f.txt"]), 3).await;
        assert!(!marked(&index, LIB).await?.contains("/f.txt"));
        assert_consistent(&index).await
    }

    #[tokio::test]
    async fn replace_archive_replaces_the_rows_under_an_archive_and_sets_its_record() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &[archives(&["pack.zip"]), folders(&["plain"])].concat(), 1).await;
        index.replace_children(LIB, "/plain", &files(&["p.txt"]), 1).await;
        index.replace_archive(LIB, "/pack.zip", "id-1", &pack_contents(), 1).await;
        assert_eq!(
            held(&index, LIB).await?,
            set(&[
                "/pack.zip:2",
                "/plain:0",
                "/plain/p.txt:1",
                "/pack.zip/dir:0",
                "/pack.zip/a.txt:1",
                "/pack.zip/inner.zip:2",
                "/pack.zip/dir/b.txt:1",
                "/pack.zip/inner.zip/c.txt:1"
            ])
        );
        assert_eq!(marked(&index, LIB).await?, set(&["/pack.zip", "/pack.zip/dir", "/pack.zip/inner.zip"]));
        assert_eq!(index.archive_identity(LIB, "/pack.zip").await.as_deref(), Some("id-1"));
        assert_eq!(matches(&index, "c.txt").await?, vec!["/pack.zip/inner.zip/c.txt"]);

        // The next contents replace the old ones whole, whatever order they come in.
        let next = vec![
            ("/pack.zip/new/deeper".to_string(), files(&["d.txt"])),
            ("/pack.zip".to_string(), [folders(&["new"]), files(&["e.txt"])].concat()),
            ("/pack.zip/new".to_string(), folders(&["deeper"])),
        ];
        index.replace_archive(LIB, "/pack.zip", "id-2", &next, 2).await;
        assert_eq!(
            held(&index, LIB).await?,
            set(&[
                "/pack.zip:2",
                "/plain:0",
                "/plain/p.txt:1",
                "/pack.zip/new:0",
                "/pack.zip/e.txt:1",
                "/pack.zip/new/deeper:0",
                "/pack.zip/new/deeper/d.txt:1"
            ])
        );
        assert_eq!(marked(&index, LIB).await?, set(&["/pack.zip", "/pack.zip/new", "/pack.zip/new/deeper"]));
        assert_eq!(index.archive_identity(LIB, "/pack.zip").await.as_deref(), Some("id-2"));
        assert!(matches(&index, "c.txt").await?.is_empty(), "the old rows leave the trigram table");

        // An archive that cannot be opened is an Entry without contents, and still has its folder row.
        index.replace_archive(LIB, "/pack.zip", "id-3", &[], 3).await;
        assert_eq!(held(&index, LIB).await?, set(&["/pack.zip:2", "/plain:0", "/plain/p.txt:1"]));
        assert_eq!(marked(&index, LIB).await?, set(&["/pack.zip"]));
        assert_eq!(index.archive_identity(LIB, "/pack.zip").await.as_deref(), Some("id-3"));

        // An archive the index did not hold yet is added, with the folders above it.
        index
            .replace_archive(LIB, "/new/place/other.zip", "id-4", &[("/new/place/other.zip".to_string(), files(&["o.txt"]))], 3)
            .await;
        assert!(
            held(&index, LIB)
                .await?
                .is_superset(&set(&["/new:0", "/new/place:0", "/new/place/other.zip:2", "/new/place/other.zip/o.txt:1"]))
        );
        assert_eq!(marked(&index, LIB).await?, set(&["/pack.zip", "/new/place/other.zip"]));
        assert_consistent(&index).await
    }

    #[tokio::test]
    async fn the_record_of_an_archive_is_read_set_and_forgotten() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &archives(&["a.zip", "b.zip"]), 1).await;
        assert_eq!(index.archive_identity(LIB, "/a.zip").await, None, "an archive is held before its record is");

        index.replace_archive(LIB, "/a.zip", "one", &[("/a.zip".to_string(), files(&["x.txt"]))], 1).await;
        assert_eq!(index.archive_identity(LIB, "/a.zip").await.as_deref(), Some("one"));
        assert_eq!(index.archive_identity("other", "/a.zip").await, None, "a record belongs to a Library");

        index.set_archive_identity(LIB, "/a.zip", "two").await;
        assert_eq!(index.archive_identity(LIB, "/a.zip").await.as_deref(), Some("two"));
        index.set_archive_identity(LIB, "/b.zip", "three").await;
        assert_eq!(index.archive_identity(LIB, "/b.zip").await, None, "setting creates no record");

        index.forget_archive(LIB, "/a.zip").await;
        assert_eq!(index.archive_identity(LIB, "/a.zip").await, None);
        assert_eq!(held(&index, LIB).await?.contains("/a.zip/x.txt:1"), true, "forgetting leaves the rows");
        Ok(())
    }

    /// The paths of the archives the index holds a record of.
    async fn records(index: &NameIndex, library: &str) -> TestResult<BTreeSet<String>> {
        wait_written(index).await;
        let paths: Vec<String> = sqlx::query_scalar("SELECT path FROM name_archives WHERE library_id = ?")
            .bind(library)
            .fetch_all(pool(index))
            .await?;
        Ok(paths.into_iter().collect())
    }

    /// Holds the archive at `path` (in the folder above it, which must exist or be made) with a record and the given files directly inside it.
    async fn hold_archive(index: &NameIndex, path: &str, identity: &str, inside: &[&str]) {
        let (parent, name) = EntryPath::split(path).expect("an archive has a name");
        index.upsert(LIB, &parent, NameKind::Folder, 1).await;
        index.replace_children(LIB, &parent, &archives(&[&name]), 1).await;
        index.replace_archive(LIB, path, identity, &[(path.to_string(), files(inside))], 1).await;
    }

    #[tokio::test]
    async fn deleting_an_archive_or_a_folder_that_holds_one_removes_its_rows_and_record() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &folders(&["shelf"]), 1).await;
        hold_archive(&index, "/a.zip", "a", &["a.txt"]).await;
        hold_archive(&index, "/b.zip", "b", &["b.txt"]).await;
        hold_archive(&index, "/shelf/c.zip", "c", &["c.txt"]).await;
        index
            .replace_archive(
                LIB,
                "/shelf/c.zip",
                "c",
                &[("/shelf/c.zip".to_string(), [files(&["c.txt"]), archives(&["n.zip"])].concat())],
                1,
            )
            .await;
        assert_eq!(records(&index, LIB).await?, set(&["/a.zip", "/b.zip", "/shelf/c.zip"]));

        index.remove(LIB, "/a.zip").await;
        assert_eq!(records(&index, LIB).await?, set(&["/b.zip", "/shelf/c.zip"]));
        assert!(
            !held(&index, LIB).await?.iter().any(|entry| entry.starts_with("/a.zip")),
            "the Entry and what is inside it are gone"
        );
        assert!(!marked(&index, LIB).await?.contains("/a.zip"));

        index.remove(LIB, "/shelf").await;
        assert_eq!(records(&index, LIB).await?, set(&["/b.zip"]));
        assert_eq!(held(&index, LIB).await?, set(&["/b.zip:2", "/b.zip/b.txt:1"]));
        assert_eq!(marked(&index, LIB).await?, set(&["/b.zip"]));
        assert_consistent(&index).await
    }

    #[tokio::test]
    async fn a_sweep_removes_the_rows_and_record_of_an_archive_it_did_not_see() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        hold_archive(&index, "/gone.zip", "g", &["g.txt"]).await;
        hold_archive(&index, "/kept.zip", "k", &["k.txt"]).await;
        // The next aggregation sees only `kept.zip`, and skips it because its record is unchanged.
        index.replace_children(LIB, "/", &archives(&["kept.zip"]), 2).await;
        index.keep(LIB, "/kept.zip", 2).await;
        index.sweep(LIB, "/", 2).await;
        assert_eq!(held(&index, LIB).await?, set(&["/kept.zip:2", "/kept.zip/k.txt:1"]));
        assert_eq!(records(&index, LIB).await?, set(&["/kept.zip"]));
        assert_eq!(marked(&index, LIB).await?, set(&["/kept.zip"]));
        assert_consistent(&index).await
    }

    #[tokio::test]
    async fn changing_the_kind_of_an_archive_removes_its_rows_and_record() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        hold_archive(&index, "/a.zip", "a", &["a.txt"]).await;
        hold_archive(&index, "/b.zip", "b", &["b.txt"]).await;

        // An archive replaced by a plain file, and by a folder.
        index.replace_children(LIB, "/", &[files(&["a.zip"]), folders(&["b.zip"])].concat(), 2).await;
        assert_eq!(held(&index, LIB).await?, set(&["/a.zip:1", "/b.zip:0"]));
        assert!(records(&index, LIB).await?.is_empty());
        assert!(marked(&index, LIB).await?.is_empty(), "a folder that replaced an archive is not marked");
        assert_consistent(&index).await
    }

    #[tokio::test]
    async fn rename_moves_the_rows_marks_and_records_of_archives() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &folders(&["shelf", "dest"]), 1).await;
        hold_archive(&index, "/a.zip", "a", &["a.txt"]).await;
        index
            .replace_archive(
                LIB,
                "/a.zip",
                "a",
                &[
                    ("/a.zip".to_string(), [folders(&["d"]), archives(&["n.zip"])].concat()),
                    ("/a.zip/d".to_string(), files(&["x.txt"])),
                ],
                1,
            )
            .await;
        hold_archive(&index, "/shelf/b.zip", "b", &["b.txt"]).await;
        hold_archive(&index, "/dest/over.zip", "over", &["old.txt"]).await;

        // An archive moves with its rows, marks, and record.
        index.rename(LIB, "/a.zip", "/dest/moved.zip").await;
        assert_eq!(
            held(&index, LIB).await?,
            set(&[
                "/shelf:0",
                "/dest:0",
                "/shelf/b.zip:2",
                "/shelf/b.zip/b.txt:1",
                "/dest/over.zip:2",
                "/dest/over.zip/old.txt:1",
                "/dest/moved.zip:2",
                "/dest/moved.zip/d:0",
                "/dest/moved.zip/n.zip:2",
                "/dest/moved.zip/d/x.txt:1"
            ])
        );
        assert_eq!(
            marked(&index, LIB).await?,
            set(&["/shelf/b.zip", "/dest/over.zip", "/dest/moved.zip", "/dest/moved.zip/d", "/dest/moved.zip/n.zip"])
        );
        assert_eq!(records(&index, LIB).await?, set(&["/shelf/b.zip", "/dest/over.zip", "/dest/moved.zip"]));
        assert_eq!(index.archive_identity(LIB, "/dest/moved.zip").await.as_deref(), Some("a"));

        // A folder that holds an archive moves with the archive's rows and record.
        index.rename(LIB, "/shelf", "/dest/shelf2").await;
        assert_eq!(records(&index, LIB).await?, set(&["/dest/shelf2/b.zip", "/dest/over.zip", "/dest/moved.zip"]));
        assert!(held(&index, LIB).await?.contains("/dest/shelf2/b.zip/b.txt:1"));
        assert!(marked(&index, LIB).await?.contains("/dest/shelf2/b.zip"));

        // An archive that replaces another takes its place with its own record.
        index.rename(LIB, "/dest/moved.zip", "/dest/over.zip").await;
        assert_eq!(records(&index, LIB).await?, set(&["/dest/shelf2/b.zip", "/dest/over.zip"]));
        assert_eq!(index.archive_identity(LIB, "/dest/over.zip").await.as_deref(), Some("a"));
        assert!(!held(&index, LIB).await?.contains("/dest/over.zip/old.txt:1"), "what the destination held is gone");
        assert!(held(&index, LIB).await?.contains("/dest/over.zip/d/x.txt:1"));
        assert_consistent(&index).await
    }

    /// Concurrency: a move during an aggregation.
    #[tokio::test]
    async fn a_moved_archive_survives_the_sweep_of_a_running_aggregation() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        hold_archive(&index, "/a.zip", "a", &["a.txt"]).await;
        index.replace_children(LIB, "/", &folders(&["dest"]), 1).await;
        // An aggregation of generation 5 has begun and has listed the destination's folder, but not the source's.
        index.begin_scan(LIB, 5).await;
        index.replace_children(LIB, "/", &folders(&["dest"]), 5).await;
        index.rename(LIB, "/a.zip", "/dest/a.zip").await;
        index.sweep(LIB, "/", 5).await;
        assert_eq!(
            held(&index, LIB).await?,
            set(&["/dest:0", "/dest/a.zip:2", "/dest/a.zip/a.txt:1"]),
            "the rows inside the moved archive are kept"
        );
        assert_eq!(records(&index, LIB).await?, set(&["/dest/a.zip"]));
        Ok(())
    }

    /// Data corruption: an index that missed a write must not answer.
    #[tokio::test]
    async fn an_error_stops_the_index_for_the_process_and_the_next_startup_discards_it() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &files(&["a.txt"]), 1).await;
        index.mark_usable(LIB, 1).await;
        assert!(index.is_usable(LIB).await);
        // An I/O error while running: the pool can no longer be used.
        pool(&index).close().await;
        index.replace_children(LIB, "/", &files(&["b.txt"]), 2).await;
        wait_written(&index).await;
        assert!(!index.is_usable(LIB).await, "the index stops answering");
        index.replace_children(LIB, "/", &files(&["c.txt"]), 3).await;
        assert!(dir.path().join("listing").join(BROKEN_MARKER_NAME).exists());

        let reopened = open(&dir).await;
        assert!(!reopened.is_usable(LIB).await, "a Library waits for a full aggregation again");
        assert!(held(&reopened, LIB).await?.is_empty());
        assert!(!dir.path().join("listing").join(BROKEN_MARKER_NAME).exists());
        Ok(())
    }

    #[tokio::test]
    async fn an_entry_renamed_to_a_hidden_path_leaves_the_index() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index
            .replace_children(LIB, "/", &[files(&["visible.png", "other.png"]), folders(&["folder"])].concat(), 1)
            .await;
        index.replace_children(LIB, "/folder", &files(&["inside.png"]), 1).await;
        hold_archive(&index, "/a.zip", "a", &["a.txt"]).await;
        hold_archive(&index, "/b.zip", "b", &["b.txt"]).await;

        index.rename(LIB, "/a.zip", "/.a.zip").await;
        index.rename(LIB, "/b.zip", "/.hidden-folder/b.zip").await;
        index.rename(LIB, "/visible.png", "/.visible.png").await;
        index.rename(LIB, "/folder", "/.folder").await;
        index.rename(LIB, "/other.png", "/.hidden-folder/other.png").await;
        assert_eq!(held(&index, LIB).await?, set(&[]));
        assert!(matches(&index, "visible").await?.is_empty() && matches(&index, "inside").await?.is_empty());
        assert!(records(&index, LIB).await?.is_empty(), "the records of hidden archives go too");
        assert!(marked(&index, LIB).await?.is_empty());
        assert_consistent(&index).await
    }

    #[tokio::test]
    async fn a_full_aggregation_whose_generation_went_back_starts_the_index_again() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.begin_scan(LIB, 4).await;
        index.replace_children(LIB, "/", &files(&["a.txt"]), 4).await;
        index.mark_usable(LIB, 4).await;
        index.begin_scan(LIB, 5).await;
        assert!(index.is_usable(LIB).await, "a later aggregation keeps the index usable while it runs");
        assert_eq!(held(&index, LIB).await?, set(&["/a.txt:1"]));

        // Only the timeline index was recreated, so its generations count from 1 again while the rows carry older ones.
        index.begin_scan(LIB, 1).await;
        assert!(!index.is_usable(LIB).await);
        assert!(held(&index, LIB).await?.is_empty(), "rows stamped by the earlier generations could never be swept");
        index.replace_children(LIB, "/", &files(&["b.txt"]), 1).await;
        index.sweep(LIB, "/", 1).await;
        index.mark_usable(LIB, 1).await;
        assert_eq!(held(&index, LIB).await?, set(&["/b.txt:1"]));
        assert_consistent(&index).await
    }

    /// Concurrency: the query of an abandoned search must not go on.
    #[tokio::test]
    async fn a_search_stops_when_its_cursor_is_dropped() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        let names = (0..3000).map(|number| format!("match_{number:04}.txt")).collect::<Vec<_>>();
        let rows = names.iter().map(|name| NameRow::new(name, NameKind::File)).collect::<Vec<_>>();
        index.replace_children(LIB, "/", &rows, 1).await;
        index.mark_usable(LIB, 1).await;

        let query = || NameQuery {
            library: LIB.to_string(),
            location: "/".to_string(),
            terms: vec!["match".to_string()],
            kinds: EntryKinds::all(),
            inside_archives: false,
        };
        let mut cursor = index.search(query()).expect("the index can search");
        let first = cursor.next().await?.expect("there are matches");
        assert_eq!(first.len(), SEARCH_BATCH);
        let task = cursor.task.abort_handle();
        drop(cursor);
        for _ in 0..200 {
            if task.is_finished() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(task.is_finished(), "the query stops with its cursor");
        // Nothing else is hurt by it.
        assert!(index.is_usable(LIB).await);
        let mut all = index.search(query()).expect("the index can search");
        let mut total = 0;
        while let Some(batch) = all.next().await? {
            total += batch.len();
        }
        assert_eq!(total, 3000);
        Ok(())
    }

    /// Data corruption: a damaged file must not reach a listing.
    #[tokio::test]
    async fn a_structurally_corrupt_file_stops_the_index_and_is_discarded_next_time() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        let rows = (0..2000).map(|number| NameRow::new(&format!("entry_{number:05}.txt"), NameKind::File)).collect::<Vec<_>>();
        index.replace_children(LIB, "/", &rows, 1).await;
        index.mark_usable(LIB, 1).await;
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(pool(&index)).await?;
        pool(&index).close().await;
        drop(index);

        // A valid SQLite header with damaged pages behind it: the cheap checks of opening pass, the integrity check does not.
        let file = dir.path().join("listing").join(DATABASE_FILE_NAME);
        let mut bytes = std::fs::read(&file)?;
        assert!(bytes.len() > 4096 * 20);
        // The pages the cheap checks of opening read are near the front, so damage the second half.
        let (from, to) = (bytes.len() / 2 / 4096 * 4096, bytes.len() * 9 / 10 / 4096 * 4096);
        for byte in &mut bytes[from..to] {
            *byte = 0xFF;
        }
        std::fs::write(&file, bytes)?;
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(dir.path().join("listing").join(format!("{DATABASE_FILE_NAME}{suffix}")));
        }

        let corrupt = open(&dir).await;
        assert!(!corrupt.is_usable(LIB).await, "the index stops answering");
        assert!(dir.path().join("listing").join(BROKEN_MARKER_NAME).exists());
        // Windows cannot remove the file while a connection from this pool is still open.
        pool(&corrupt).close().await;
        drop(corrupt);

        let rebuilt = open(&dir).await;
        assert!(!rebuilt.is_usable(LIB).await, "a Library waits for a full aggregation again");
        assert!(held(&rebuilt, LIB).await?.is_empty());
        rebuilt.replace_children(LIB, "/", &files(&["a.txt"]), 1).await;
        assert_eq!(held(&rebuilt, LIB).await?, set(&["/a.txt:1"]));
        Ok(())
    }

    #[tokio::test]
    async fn the_index_answers_nothing_until_its_file_has_been_checked() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.replace_children(LIB, "/", &files(&["a.txt"]), 1).await;
        index.mark_usable(LIB, 1).await;
        pool(&index).close().await;
        let query = || NameQuery {
            library: LIB.to_string(),
            location: "/".to_string(),
            terms: vec!["a.t".to_string()],
            kinds: EntryKinds::all(),
            inside_archives: false,
        };
        // The check runs in a task of its own, which does not start before this test waits.
        let index = NameIndex::open(&dir.path().join("listing")).await;
        assert!(!index.is_serving() && !index.is_usable(LIB).await, "an unchecked file is not trusted");
        assert!(index.search(query()).is_none());
        assert!(index.lookup(LIB, &["/a.txt".to_string()], &[], EntryKinds::all(), false).await.is_none());

        assert!(tokio::time::timeout(HANG, index.is_usable_checked(LIB)).await?);
        assert!(index.search(query()).is_some());
        assert_eq!(
            index.lookup(LIB, &["/a.txt".to_string()], &[], EntryKinds::all(), false).await.map(|hits| hits.len()),
            Some(1)
        );
        Ok(())
    }

    /// Concurrency: a move during an aggregation.
    #[tokio::test]
    async fn an_entry_moved_during_a_full_aggregation_survives_its_sweep() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.begin_scan(LIB, 1).await;
        index.replace_children(LIB, "/", &folders(&["from", "into"]), 1).await;
        index
            .replace_children(LIB, "/from", &[files(&["moved.txt", "stays.txt"]), folders(&["tree"])].concat(), 1)
            .await;
        index.replace_children(LIB, "/from/tree", &files(&["leaf.txt"]), 1).await;
        index.sweep(LIB, "/", 1).await;
        index.mark_usable(LIB, 1).await;

        // The next full aggregation has listed the destination's folder but not the source's when the Entries are moved.
        index.begin_scan(LIB, 2).await;
        index.replace_children(LIB, "/", &folders(&["from", "into"]), 2).await;
        index.replace_children(LIB, "/into", &[], 2).await;
        index.rename(LIB, "/from/moved.txt", "/into/moved.txt").await;
        index.rename(LIB, "/from/tree", "/into/tree").await;
        index.replace_children(LIB, "/from", &files(&["stays.txt"]), 2).await;
        index.sweep(LIB, "/", 2).await;
        assert_eq!(
            held(&index, LIB).await?,
            set(&["/from:0", "/into:0", "/from/stays.txt:1", "/into/moved.txt:1", "/into/tree:0", "/into/tree/leaf.txt:1"]),
            "what was moved is not swept for having been listed at its old place"
        );
        assert_consistent(&index).await
    }

    /// Concurrency: a move during an aggregation.
    #[tokio::test]
    async fn an_entry_moved_into_a_folder_the_index_did_not_hold_survives_the_sweep() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = open(&dir).await;
        index.begin_scan(LIB, 1).await;
        index.replace_children(LIB, "/", &folders(&["from"]), 1).await;
        index.replace_children(LIB, "/from", &files(&["moved.txt"]), 1).await;
        index.sweep(LIB, "/", 1).await;
        index.mark_usable(LIB, 1).await;

        // The new folders were made by the daemon after the aggregation listed the root, so the index has never seen them.
        index.begin_scan(LIB, 2).await;
        index.replace_children(LIB, "/", &folders(&["from"]), 2).await;
        index.rename(LIB, "/from/moved.txt", "/new/deeper/moved.txt").await;
        index.replace_children(LIB, "/from", &[], 2).await;
        index.sweep(LIB, "/", 2).await;
        assert_eq!(held(&index, LIB).await?, set(&["/from:0", "/new:0", "/new/deeper:0", "/new/deeper/moved.txt:1"]));
        assert_consistent(&index).await
    }
}
