use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use futures::TryStreamExt as _;
use sqlx::{
    QueryBuilder, Row as _, Sqlite, SqlitePool, Transaction,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous},
};
use tokio::sync::mpsc;

use crate::{
    prelude::*,
    service::{listing::EntryKinds, path_range::PathRange},
};
use schema::NameSchema;

use super::{EntryPath, NameHit, NameKind, NameQuery, NameRow};

mod schema;

pub const DATABASE_FILE_NAME: &str = "names.db";
/// The number of stale Entries a sweep deletes in one transaction.
const SWEEP_BATCH: i64 = 2000;
/// How many new Entries one multi-row INSERT carries.
const INSERT_CHUNK: usize = 100;
/// How many ids one UPDATE carries.
const ID_CHUNK: usize = 500;
/// How many matches a search hands over at once.
pub const SEARCH_BATCH: usize = 64;

/// The direct children that aggregation enumerated in a folder.
pub struct FolderChildren {
    pub library: String,
    pub parent: String,
    pub rows: Vec<NameRow>,
    pub generation: i64,
}

/// What is inside an archive, by the path of each folder in it, the archive's own path for its direct children.
pub struct ArchiveContents {
    pub library: String,
    pub path: String,
    pub identity: String,
    pub folders: Vec<(String, Vec<NameRow>)>,
    pub generation: i64,
}

/// The tables of the name index. Only `NameIndex` and its writer call it.
///
/// Every path given to it is clean (`EntryPath::clean`). It does not decide what an error means for the index: `Health` does.
#[derive(Clone)]
pub struct NameRepo {
    pub(super) db: SqlitePool,
}

impl NameRepo {
    /// Opens the file in `dir`, creating it when there is none. A file of another version or one that cannot be read is an error.
    pub async fn open(dir: &Path) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(dir.join(DATABASE_FILE_NAME))
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            // The index is rebuilt by aggregation, so a lost tail after a crash costs nothing.
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(std::time::Duration::from_secs(30));
        let db = SqlitePool::connect_with(options).await?;
        match Self::prepare(&db).await {
            Ok(()) => Ok(Self { db }),
            Err(error) => {
                db.close().await;
                Err(error)
            }
        }
    }

    /// Creates the tables of a new file, and rejects a file of another version or one whose schema cannot be read.
    async fn prepare(db: &SqlitePool) -> Result<()> {
        let version: i64 = sqlx::query_scalar("PRAGMA user_version").fetch_one(db).await?;
        let tables: i64 = sqlx::query_scalar("SELECT count(*) FROM sqlite_master").fetch_one(db).await?;
        if tables > 0 && version != NameSchema::VERSION {
            return Err(Error::new(ErrorKind::InvalidFormat).with_message("unknown name index format"));
        }
        for statement in NameSchema::TABLES {
            sqlx::query(*statement).execute(db).await?;
        }
        sqlx::query(sqlx::AssertSqlSafe(format!("PRAGMA user_version = {}", NameSchema::VERSION)))
            .execute(db)
            .await?;
        // Reads a row of each table, so a file that opens but is damaged fails here and not in the middle of aggregation.
        for statement in [
            "SELECT 1 FROM name_entries LIMIT 1",
            "SELECT 1 FROM name_folders LIMIT 1",
            "SELECT 1 FROM name_libraries LIMIT 1",
            "SELECT 1 FROM name_archives LIMIT 1",
        ] {
            sqlx::query(statement).fetch_optional(db).await?;
        }
        Ok(())
    }

    /// Deletes the file in `dir`, which must not be open.
    pub async fn delete_file(dir: &Path) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = tokio::fs::remove_file(dir.join(format!("{DATABASE_FILE_NAME}{suffix}"))).await;
        }
    }

    /// Runs SQLite's quick integrity check over the whole file.
    pub async fn check_integrity(&self) -> Result<()> {
        let verdict: String = sqlx::query_scalar("PRAGMA quick_check(1)").fetch_one(&self.db).await?;
        if verdict != "ok" {
            return Err(Error::new(ErrorKind::InvalidFormat).with_message(format!("the name index failed its integrity check: {verdict}")));
        }
        Ok(())
    }

    async fn begin(&self) -> Result<Transaction<'static, Sqlite>> {
        // Several Libraries write at once, so take the write lock from the start and wait for the others instead of failing.
        Ok(self.db.begin_with("BEGIN IMMEDIATE").await?)
    }

    // ---- State of a Library ----

    pub async fn is_usable(&self, library: &str) -> Result<bool> {
        let found: Option<i64> = sqlx::query_scalar("SELECT 1 FROM name_libraries WHERE library_id = ?")
            .bind(library)
            .fetch_optional(&self.db)
            .await?;
        Ok(found.is_some())
    }

    pub async fn mark_usable(&self, library: &str, generation: i64) -> Result<()> {
        sqlx::query(
            "INSERT INTO name_libraries (library_id, usable_generation) VALUES (?, ?) ON CONFLICT (library_id) DO UPDATE SET usable_generation = MAX(usable_generation, excluded.usable_generation)",
        )
        .bind(library)
        .bind(generation)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Records the generation of a full aggregation that begins. When it is not above the last one, what the Library had is deleted, and the Library
    /// is no longer usable.
    pub async fn begin_scan(&self, library: &str, generation: i64) -> Result<()> {
        let mut tx = self.begin().await?;
        let previous = Self::scan_generation(&mut tx, library).await?;
        if previous.is_some_and(|previous| previous >= generation) {
            Self::delete_inside(&mut tx, library, "/").await?;
            sqlx::query("DELETE FROM name_libraries WHERE library_id = ?").bind(library).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO name_scans (library_id, generation) VALUES (?, ?) ON CONFLICT (library_id) DO UPDATE SET generation = excluded.generation")
            .bind(library)
            .bind(generation)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// The generation of the last full aggregation that began.
    async fn scan_generation(tx: &mut Transaction<'_, Sqlite>, library: &str) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar("SELECT generation FROM name_scans WHERE library_id = ?")
            .bind(library)
            .fetch_optional(&mut **tx)
            .await?)
    }

    // ---- Reading ----

    /// Sends the Entries that match `query` in batches, and stops when the receiver is gone.
    ///
    /// Terms of 3 or more characters go to the trigram table as quoted phrases, and shorter ones are compared with `instr` on the normalized name.
    pub async fn search(&self, query: &NameQuery, sender: &mpsc::Sender<Result<Vec<NameHit>>>) -> Result<()> {
        let (long, short): (Vec<&String>, Vec<&String>) = query.terms.iter().partition(|term| term.chars().count() >= 3);
        let mut sql = QueryBuilder::<Sqlite>::new("SELECT f.path AS folder, e.name AS name, e.kind AS kind FROM ");
        if long.is_empty() {
            sql.push("name_entries e JOIN name_folders f ON f.id = e.parent_id WHERE ");
        } else {
            let phrases = long.iter().map(|term| format!("\"{}\"", term.replace('"', "\"\""))).collect::<Vec<_>>();
            sql.push("name_fts t JOIN name_entries e ON e.id = t.rowid JOIN name_folders f ON f.id = e.parent_id WHERE name_fts MATCH ")
                .push_bind(phrases.join(" AND "))
                .push(" AND ");
        }
        sql.push("f.library_id = ").push_bind(query.library.as_str());
        PathRange::of(&EntryPath::clean(&query.location)).push_at_or_under(&mut sql, "f.path");
        Self::push_filter(&mut sql, short, query.kinds, query.inside_archives);

        let mut rows = sql.build().fetch(&self.db);
        let mut batch = Vec::with_capacity(SEARCH_BATCH);
        while let Some(row) = rows.try_next().await? {
            batch.push(NameHit {
                path: EntryPath::join(row.try_get("folder")?, row.try_get("name")?),
                kind: NameKind::from_code(row.try_get("kind")?),
            });
            if batch.len() >= SEARCH_BATCH && sender.send(Ok(std::mem::take(&mut batch))).await.is_err() {
                return Ok(());
            }
        }
        if !batch.is_empty() {
            let _ = sender.send(Ok(batch)).await;
        }
        Ok(())
    }

    /// Of `paths`, those held as one of `kinds` whose names contain all the terms.
    pub async fn lookup(&self, library: &str, paths: &[String], terms: &[String], kinds: EntryKinds, inside_archives: bool) -> Result<Vec<NameHit>> {
        let mut hits = Vec::new();
        for path in paths {
            let Some((parent, name)) = EntryPath::split(path) else {
                continue;
            };
            let mut sql = QueryBuilder::<Sqlite>::new("SELECT e.kind FROM name_entries e JOIN name_folders f ON f.id = e.parent_id WHERE f.library_id = ");
            sql.push_bind(library).push(" AND f.path = ").push_bind(parent).push(" AND e.name = ").push_bind(name);
            Self::push_filter(&mut sql, terms, kinds, inside_archives);
            if let Some(kind) = sql.build_query_scalar().fetch_optional(&self.db).await? {
                hits.push(NameHit {
                    path: EntryPath::clean(path),
                    kind: NameKind::from_code(kind),
                });
            }
        }
        Ok(hits)
    }

    /// Appends the conditions on an Entry `e` in the folder `f`: that its normalized name contains every term, that it is of one of `kinds`, and,
    /// unless `inside_archives`, that it is outside archives.
    ///
    /// Every query of the index leaves out the insides of archives by this condition on the folder row, which is an archive or inside one.
    fn push_filter<'a>(sql: &mut QueryBuilder<Sqlite>, terms: impl IntoIterator<Item = &'a String>, kinds: EntryKinds, inside_archives: bool) {
        if !inside_archives {
            sql.push(" AND f.archive = 0");
        }
        for term in terms {
            sql.push(" AND instr(COALESCE(e.norm, e.name), ").push_bind(term.as_str()).push(") > 0");
        }
        if kinds != EntryKinds::all() {
            let codes = kinds.iter().map(|kind| NameKind::of(kind).code().to_string()).collect::<Vec<_>>();
            sql.push(format_args!(" AND e.kind IN ({})", codes.join(", ")));
        }
    }

    // ---- Writing Entries ----

    /// Writes the children of the folders in one transaction, stamping them with the generation of each folder. Children that are held and not
    /// listed are left for `sweep`.
    pub async fn write_children(&self, folders: &[FolderChildren]) -> Result<()> {
        let mut tx = self.begin().await?;
        for folder in folders {
            Self::write_folder(&mut tx, &folder.library, &folder.parent, &folder.rows, folder.generation).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Writes the children of one folder. New ones go in with multi-row INSERTs.
    async fn write_folder(tx: &mut Transaction<'_, Sqlite>, library: &str, parent: &str, children: &[NameRow], generation: i64) -> Result<()> {
        let parent_id = Self::ensure_folder(tx, library, parent, generation).await?;
        let held: Vec<(i64, String, i64, i64)> = sqlx::query_as("SELECT id, name, kind, generation FROM name_entries WHERE parent_id = ?")
            .bind(parent_id)
            .fetch_all(&mut **tx)
            .await?;
        let held = held
            .into_iter()
            .map(|(id, name, kind, stamped)| (name, (id, NameKind::from_code(kind), stamped)))
            .collect::<HashMap<_, _>>();
        let mut seen = HashSet::new();
        let mut fresh = Vec::new();
        let mut restamp = Vec::new();
        for child in children {
            if !seen.insert(child.name.as_str()) {
                continue;
            }
            match held.get(&child.name) {
                None => fresh.push(child),
                Some((id, kind, stamped)) => {
                    if *kind != child.kind {
                        Self::change_kind(tx, library, *id, *kind, parent, child).await?;
                    }
                    if *stamped < generation {
                        restamp.push(*id);
                    }
                }
            }
        }
        for ids in restamp.chunks(ID_CHUNK) {
            let mut sql = QueryBuilder::<Sqlite>::new("UPDATE name_entries SET generation = ");
            sql.push_bind(generation).push(" WHERE id IN (");
            let mut list = sql.separated(", ");
            for id in ids {
                list.push_bind(*id);
            }
            sql.push(")").build().execute(&mut **tx).await?;
        }
        for rows in fresh.chunks(INSERT_CHUNK) {
            Self::insert_entries(tx, library, parent_id, parent, rows, generation).await?;
        }
        Ok(())
    }

    /// Writes one Entry with the folders above it. The root of the Library is only made sure to be held.
    pub async fn upsert(&self, library: &str, path: &str, kind: NameKind, generation: i64) -> Result<()> {
        let mut tx = self.begin().await?;
        match EntryPath::split(path) {
            Some((parent, name)) => {
                Self::put_entry(&mut tx, library, &parent, &NameRow::new(&name, kind), generation).await?;
            }
            None => {
                Self::ensure_folder(&mut tx, library, "/", generation).await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    /// Replaces what is under the archive and sets its record, in one transaction. The root of a Library is not an archive.
    pub async fn replace_archive(&self, contents: ArchiveContents) -> Result<()> {
        let ArchiveContents {
            library,
            path,
            identity,
            mut folders,
            generation,
        } = contents;
        let Some((parent, name)) = EntryPath::split(&path) else {
            return Ok(());
        };
        let mut tx = self.begin().await?;
        let (id, held) = Self::put_entry(&mut tx, &library, &parent, &NameRow::new(&name, NameKind::Archive), generation).await?;
        if held == Some(NameKind::Archive) {
            Self::delete_inside(&mut tx, &library, &path).await?;
            Self::insert_folder_row(&mut tx, &library, id, &path, true).await?;
        }
        // A folder's path starts with its parent's, so sorting writes every folder after the one it is in.
        folders.sort_by(|a, b| a.0.cmp(&b.0));
        let inside = format!("{path}/");
        for (folder, rows) in &folders {
            if *folder == path || folder.starts_with(&inside) {
                Self::write_folder(&mut tx, &library, folder, rows, generation).await?;
            }
        }
        sqlx::query("INSERT INTO name_archives (library_id, path, identity) VALUES (?, ?, ?) ON CONFLICT (library_id, path) DO UPDATE SET identity = excluded.identity")
            .bind(library)
            .bind(path)
            .bind(identity)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Writes one Entry in the folder `parent`, which is made when it is not held, and returns its id and the kind it was held as before.
    /// A later generation that it has is kept.
    async fn put_entry(tx: &mut Transaction<'_, Sqlite>, library: &str, parent: &str, row: &NameRow, generation: i64) -> Result<(i64, Option<NameKind>)> {
        let parent_id = Self::ensure_folder(tx, library, parent, generation).await?;
        let Some((id, held)) = Self::child(tx, parent_id, &row.name).await? else {
            return Ok((Self::insert_entry(tx, library, parent_id, parent, row, generation).await?, None));
        };
        if held != row.kind {
            Self::change_kind(tx, library, id, held, parent, row).await?;
        }
        Self::stamp_entry(tx, id, generation).await?;
        Ok((id, Some(held)))
    }

    /// Adds an Entry that is not in the index, with its trigrams, and with its folder row when it is a folder or an archive.
    async fn insert_entry(tx: &mut Transaction<'_, Sqlite>, library: &str, parent_id: i64, parent: &str, row: &NameRow, generation: i64) -> Result<i64> {
        let (normalized, stored) = row.normalized();
        let id: i64 = sqlx::query_scalar("INSERT INTO name_entries (parent_id, name, norm, kind, generation) VALUES (?, ?, ?, ?, ?) RETURNING id")
            .bind(parent_id)
            .bind(&row.name)
            .bind(stored)
            .bind(row.kind.code())
            .bind(generation)
            .fetch_one(&mut **tx)
            .await?;
        Self::insert_trigrams(tx, id, &normalized).await?;
        if row.kind.has_contents() {
            let inside_archive = row.kind == NameKind::Archive || Self::folder_marked(tx, parent_id).await?;
            Self::insert_folder_row(tx, library, id, &EntryPath::join(parent, &row.name), inside_archive).await?;
        }
        Ok(id)
    }

    /// Adds Entries that are not in the index with three multi-row INSERTs: the Entries, their trigrams, and the folder rows of the folders and archives among them.
    async fn insert_entries(tx: &mut Transaction<'_, Sqlite>, library: &str, parent_id: i64, parent: &str, rows: &[&NameRow], generation: i64) -> Result<()> {
        let normalized = rows.iter().map(|row| row.normalized()).collect::<Vec<_>>();
        let mut sql = QueryBuilder::<Sqlite>::new("INSERT INTO name_entries (parent_id, name, norm, kind, generation) ");
        sql.push_values(rows.iter().zip(&normalized), |mut values, (row, (_, stored))| {
            values
                .push_bind(parent_id)
                .push_bind(row.name.as_str())
                .push_bind(stored.as_deref())
                .push_bind(row.kind.code())
                .push_bind(generation);
        });
        let inserted: Vec<(String, i64)> = sql.push(" RETURNING name, id").build_query_as().fetch_all(&mut **tx).await?;
        let ids = inserted.into_iter().collect::<HashMap<_, _>>();
        let id_of = |row: &NameRow| {
            ids.get(&row.name)
                .copied()
                .ok_or_else(|| Error::new(ErrorKind::UnexpectedError).with_message("an inserted name index row was not returned"))
        };

        let trigrams = rows
            .iter()
            .zip(&normalized)
            .map(|(row, (text, _))| Ok((id_of(row)?, text.as_str())))
            .collect::<Result<Vec<_>>>()?;
        QueryBuilder::<Sqlite>::new("INSERT INTO name_fts (rowid, norm) ")
            .push_values(trigrams, |mut values, (id, text)| {
                values.push_bind(id).push_bind(text);
            })
            .build()
            .execute(&mut **tx)
            .await?;

        let folders = rows
            .iter()
            .filter(|row| row.kind.has_contents())
            .map(|row| Ok((id_of(row)?, *row)))
            .collect::<Result<Vec<_>>>()?;
        if folders.is_empty() {
            return Ok(());
        }
        let inside_archive = Self::folder_marked(tx, parent_id).await?;
        QueryBuilder::<Sqlite>::new("INSERT INTO name_folders (id, library_id, path, archive) ")
            .push_values(folders, |mut values, (id, row)| {
                values
                    .push_bind(id)
                    .push_bind(library)
                    .push_bind(EntryPath::join(parent, &row.name))
                    .push_bind(inside_archive || row.kind == NameKind::Archive);
            })
            .build()
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    async fn insert_trigrams(tx: &mut Transaction<'_, Sqlite>, id: i64, normalized: &str) -> Result<()> {
        sqlx::query("INSERT INTO name_fts (rowid, norm) VALUES (?, ?)")
            .bind(id)
            .bind(normalized)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    /// An Entry of the same name became another kind, such as a file replaced by a folder: what was under the old folder or archive is gone,
    /// and so are the records of the archives under it.
    async fn change_kind(tx: &mut Transaction<'_, Sqlite>, library: &str, id: i64, old: NameKind, parent: &str, row: &NameRow) -> Result<()> {
        if old.has_contents()
            && let Some(path) = Self::folder_path(tx, id).await?
        {
            Self::delete_inside(tx, library, &path).await?;
        }
        if row.kind.has_contents() {
            let inside_archive = row.kind == NameKind::Archive || Self::path_marked(tx, library, parent).await?;
            Self::insert_folder_row(tx, library, id, &EntryPath::join(parent, &row.name), inside_archive).await?;
        }
        sqlx::query("UPDATE name_entries SET kind = ? WHERE id = ?")
            .bind(row.kind.code())
            .bind(id)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    // ---- Generations ----

    /// Stamps the Entries under the folder, and nothing else, with `generation` unless they have a later one.
    pub async fn stamp(&self, library: &str, folder: &str, generation: i64) -> Result<()> {
        let mut tx = self.begin().await?;
        Self::stamp_inside(&mut tx, library, folder, generation).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn stamp_inside(tx: &mut Transaction<'_, Sqlite>, library: &str, folder: &str, generation: i64) -> Result<()> {
        let mut sql = QueryBuilder::<Sqlite>::new("UPDATE name_entries SET generation = ");
        sql.push_bind(generation).push(" WHERE generation < ").push_bind(generation).push(" AND parent_id IN ");
        Self::push_folder_ids(&mut sql, library, folder);
        sql.build().execute(&mut **tx).await?;
        Ok(())
    }

    /// Stamps one Entry with `generation` unless it has a later one.
    async fn stamp_entry(tx: &mut Transaction<'_, Sqlite>, id: i64, generation: i64) -> Result<()> {
        sqlx::query("UPDATE name_entries SET generation = MAX(generation, ?) WHERE id = ?")
            .bind(generation)
            .bind(id)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    /// Deletes the Entries under `scope` that have a generation below `generation`, `SWEEP_BATCH` in each transaction.
    pub async fn sweep(&self, library: &str, scope: &str, generation: i64) -> Result<()> {
        loop {
            let mut sql = QueryBuilder::<Sqlite>::new("SELECT id, kind FROM name_entries WHERE generation < ");
            sql.push_bind(generation).push(" AND parent_id IN ");
            Self::push_folder_ids(&mut sql, library, scope);
            sql.push(format_args!(" LIMIT {SWEEP_BATCH}"));
            let stale: Vec<(i64, i64)> = sql.build_query_as().fetch_all(&self.db).await?;
            if stale.is_empty() {
                return Ok(());
            }
            let mut tx = self.begin().await?;
            for (id, kind) in stale {
                Self::delete_entry(&mut tx, library, id, NameKind::from_code(kind)).await?;
            }
            tx.commit().await?;
        }
    }

    // ---- Removing and moving ----

    /// Deletes the Entry at `path` and everything under it, which for the root is everything.
    pub async fn remove(&self, library: &str, path: &str) -> Result<()> {
        let mut tx = self.begin().await?;
        if EntryPath::split(path).is_none() {
            Self::delete_inside(&mut tx, library, "/").await?;
        } else {
            Self::delete_at(&mut tx, library, path).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Moves the Entry at `src`, with everything under it, to `dst`, after deleting what is there.
    ///
    /// When `dst` is hidden the Entry is deleted instead, since the index holds no hidden Entries and aggregation does not look there.
    pub async fn rename(&self, library: &str, src: &str, dst: &str) -> Result<()> {
        // A Library's root cannot be moved, and nothing asks for it, so it is not worth stopping the index for.
        if EntryPath::split(src).is_none() || EntryPath::split(dst).is_none() {
            return Ok(());
        }
        let mut tx = self.begin().await?;
        Self::delete_at(&mut tx, library, dst).await?;
        if EntryPath::is_hidden(dst) {
            Self::delete_at(&mut tx, library, src).await?;
        } else if let Some((id, kind)) = Self::entry_at(&mut tx, library, src).await? {
            Self::move_entry(&mut tx, library, id, kind, src, dst).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    async fn move_entry(tx: &mut Transaction<'_, Sqlite>, library: &str, id: i64, kind: NameKind, src: &str, dst: &str) -> Result<()> {
        let Some((parent, name)) = EntryPath::split(dst) else {
            return Ok(());
        };
        // A full aggregation in progress may already have listed the destination's folder and not the source's, and its sweep would delete what
        // it did not see. What is moved exists, and so does any folder made for it, so they carry the generation of the aggregation that is running.
        let generation: i64 = sqlx::query_scalar("SELECT generation FROM name_entries WHERE id = ?").bind(id).fetch_one(&mut **tx).await?;
        let running = Self::scan_generation(tx, library).await?;
        let generation = generation.max(running.unwrap_or(0));
        let parent_id = Self::ensure_folder(tx, library, &parent, generation).await?;

        let (normalized, stored) = NameRow::new(&name, kind).normalized();
        sqlx::query("UPDATE name_entries SET parent_id = ?, name = ?, norm = ? WHERE id = ?")
            .bind(parent_id)
            .bind(&name)
            .bind(stored)
            .bind(id)
            .execute(&mut **tx)
            .await?;
        sqlx::query("DELETE FROM name_fts WHERE rowid = ?").bind(id).execute(&mut **tx).await?;
        Self::insert_trigrams(tx, id, &normalized).await?;
        Self::stamp_entry(tx, id, generation).await?;
        if kind.has_contents() {
            Self::move_paths(tx, library, src, dst).await?;
            if let Some(running) = running {
                Self::stamp_inside(tx, library, dst, running).await?;
            }
        }
        Ok(())
    }

    /// Rewrites the paths of the folders and of the records of archives at `src` and under it. Nothing is held at `dst` but records without an Entry,
    /// which are deleted.
    async fn move_paths(tx: &mut Transaction<'_, Sqlite>, library: &str, src: &str, dst: &str) -> Result<()> {
        Self::delete_records(tx, library, dst).await?;
        // The position, counting from 1, where the part of a path after `src` begins.
        let rest = i64::try_from(src.chars().count() + 1)?;
        for table in ["name_folders", "name_archives"] {
            let mut sql = QueryBuilder::<Sqlite>::new(format!("UPDATE {table} SET path = "));
            sql.push_bind(dst).push(" || substr(path, ").push_bind(rest).push(") WHERE ");
            Self::push_range(&mut sql, library, src);
            sql.build().execute(&mut **tx).await?;
        }
        Ok(())
    }

    async fn delete_at(tx: &mut Transaction<'_, Sqlite>, library: &str, path: &str) -> Result<()> {
        if let Some((id, kind)) = Self::entry_at(tx, library, path).await? {
            Self::delete_entry(tx, library, id, kind).await?;
        }
        Ok(())
    }

    /// Deletes an Entry and, for a folder or an archive, everything inside it and the records of the archives at or under it.
    async fn delete_entry(tx: &mut Transaction<'_, Sqlite>, library: &str, id: i64, kind: NameKind) -> Result<()> {
        if kind.has_contents()
            && let Some(path) = Self::folder_path(tx, id).await?
        {
            Self::delete_inside(tx, library, &path).await?;
        }
        sqlx::query("DELETE FROM name_fts WHERE rowid = ?").bind(id).execute(&mut **tx).await?;
        sqlx::query("DELETE FROM name_entries WHERE id = ?").bind(id).execute(&mut **tx).await?;
        Ok(())
    }

    /// Deletes everything inside the folder at `path`, the folder rows of that range, including the folder's own row, and the records of the archives
    /// at or under `path`. The folder's own Entry is not deleted.
    async fn delete_inside(tx: &mut Transaction<'_, Sqlite>, library: &str, path: &str) -> Result<()> {
        let mut sql = QueryBuilder::<Sqlite>::new("DELETE FROM name_fts WHERE rowid IN (SELECT id FROM name_entries WHERE parent_id IN ");
        Self::push_folder_ids(&mut sql, library, path);
        sql.push(")").build().execute(&mut **tx).await?;

        let mut sql = QueryBuilder::<Sqlite>::new("DELETE FROM name_entries WHERE parent_id IN ");
        Self::push_folder_ids(&mut sql, library, path);
        sql.build().execute(&mut **tx).await?;

        let mut sql = QueryBuilder::<Sqlite>::new("DELETE FROM name_folders WHERE ");
        Self::push_range(&mut sql, library, path);
        sql.build().execute(&mut **tx).await?;
        Self::delete_records(tx, library, path).await
    }

    // ---- Records of archives ----

    pub async fn archive_identity(&self, library: &str, path: &str) -> Result<Option<String>> {
        Ok(sqlx::query_scalar("SELECT identity FROM name_archives WHERE library_id = ? AND path = ?")
            .bind(library)
            .bind(path)
            .fetch_optional(&self.db)
            .await?)
    }

    /// Changes the record of the archive at `path`, if there is one.
    pub async fn set_archive_identity(&self, library: &str, path: &str, identity: &str) -> Result<()> {
        sqlx::query("UPDATE name_archives SET identity = ? WHERE library_id = ? AND path = ?")
            .bind(identity)
            .bind(library)
            .bind(path)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Deletes the record of the archive at `path`, and not its rows.
    pub async fn forget_archive(&self, library: &str, path: &str) -> Result<()> {
        sqlx::query("DELETE FROM name_archives WHERE library_id = ? AND path = ?")
            .bind(library)
            .bind(path)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Deletes the records of the archives at or under `path`.
    async fn delete_records(tx: &mut Transaction<'_, Sqlite>, library: &str, path: &str) -> Result<()> {
        let mut sql = QueryBuilder::<Sqlite>::new("DELETE FROM name_archives WHERE ");
        Self::push_range(&mut sql, library, path);
        sql.build().execute(&mut **tx).await?;
        Ok(())
    }

    // ---- Folders ----

    /// The id of the folder at `path`, creating it and the folders above it when the index does not know them yet.
    async fn ensure_folder(tx: &mut Transaction<'_, Sqlite>, library: &str, path: &str, generation: i64) -> Result<i64> {
        if let Some(id) = Self::folder_id(tx, library, path).await? {
            return Ok(id);
        }
        let mut id = Self::ensure_root(tx, library).await?;
        let mut folder = "/".to_string();
        for name in path.split('/').filter(|segment| !segment.is_empty()) {
            let child = EntryPath::join(&folder, name);
            id = match Self::folder_id(tx, library, &child).await? {
                Some(id) => id,
                None => Self::make_folder(tx, library, id, &folder, name, generation).await?,
            };
            folder = child;
        }
        Ok(id)
    }

    /// The id of the root of the Library, which is a row of its own, so that folder ids and Entry ids are one sequence.
    async fn ensure_root(tx: &mut Transaction<'_, Sqlite>, library: &str) -> Result<i64> {
        if let Some(id) = Self::folder_id(tx, library, "/").await? {
            return Ok(id);
        }
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO name_entries (parent_id, name, norm, kind, generation) VALUES (0, ?, NULL, ?, 0) ON CONFLICT (parent_id, name) DO UPDATE SET kind = excluded.kind RETURNING id",
        )
        .bind(library)
        .bind(NameKind::Folder.code())
        .fetch_one(&mut **tx)
        .await?;
        Self::insert_folder_row(tx, library, id, "/", false).await?;
        Ok(id)
    }

    /// Makes `name` in the folder `parent`, which has no folder row yet, a folder.
    async fn make_folder(tx: &mut Transaction<'_, Sqlite>, library: &str, parent_id: i64, parent: &str, name: &str, generation: i64) -> Result<i64> {
        let row = NameRow::new(name, NameKind::Folder);
        match Self::child(tx, parent_id, name).await? {
            None => Self::insert_entry(tx, library, parent_id, parent, &row, generation).await,
            // An archive on the path is the folder it is, and keeps its kind.
            Some((id, NameKind::Archive)) => {
                Self::insert_folder_row(tx, library, id, &EntryPath::join(parent, name), true).await?;
                Ok(id)
            }
            Some((id, held)) => {
                Self::change_kind(tx, library, id, held, parent, &row).await?;
                Ok(id)
            }
        }
    }

    /// Writes the folder row of the Entry `id`. `archive` is whether it is an archive or inside one.
    async fn insert_folder_row(tx: &mut Transaction<'_, Sqlite>, library: &str, id: i64, path: &str, archive: bool) -> Result<()> {
        sqlx::query("INSERT OR REPLACE INTO name_folders (id, library_id, path, archive) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(library)
            .bind(path)
            .bind(archive)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    async fn folder_id(tx: &mut Transaction<'_, Sqlite>, library: &str, path: &str) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar("SELECT id FROM name_folders WHERE library_id = ? AND path = ?")
            .bind(library)
            .bind(path)
            .fetch_optional(&mut **tx)
            .await?)
    }

    async fn folder_path(tx: &mut Transaction<'_, Sqlite>, id: i64) -> Result<Option<String>> {
        Ok(sqlx::query_scalar("SELECT path FROM name_folders WHERE id = ?").bind(id).fetch_optional(&mut **tx).await?)
    }

    /// Whether the folder with this id is an archive or inside one. A folder the index does not hold is not.
    async fn folder_marked(tx: &mut Transaction<'_, Sqlite>, id: i64) -> Result<bool> {
        let marked: Option<bool> = sqlx::query_scalar("SELECT archive FROM name_folders WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await?;
        Ok(marked.unwrap_or(false))
    }

    /// Like `folder_marked`, for the folder at `path`.
    async fn path_marked(tx: &mut Transaction<'_, Sqlite>, library: &str, path: &str) -> Result<bool> {
        match Self::folder_id(tx, library, path).await? {
            Some(id) => Self::folder_marked(tx, id).await,
            None => Ok(false),
        }
    }

    // ---- Finding Entries ----

    /// The id and kind of the Entry at `path`, if the index holds it. The root is not an Entry.
    async fn entry_at(tx: &mut Transaction<'_, Sqlite>, library: &str, path: &str) -> Result<Option<(i64, NameKind)>> {
        let Some((parent, name)) = EntryPath::split(path) else {
            return Ok(None);
        };
        match Self::folder_id(tx, library, &parent).await? {
            Some(parent_id) => Self::child(tx, parent_id, &name).await,
            None => Ok(None),
        }
    }

    /// The id and kind of the Entry `name` in the folder `parent_id`.
    async fn child(tx: &mut Transaction<'_, Sqlite>, parent_id: i64, name: &str) -> Result<Option<(i64, NameKind)>> {
        let found: Option<(i64, i64)> = sqlx::query_as("SELECT id, kind FROM name_entries WHERE parent_id = ? AND name = ?")
            .bind(parent_id)
            .bind(name)
            .fetch_optional(&mut **tx)
            .await?;
        Ok(found.map(|(id, kind)| (id, NameKind::from_code(kind))))
    }

    // ---- Conditions ----

    /// Appends the ids of the folder at `path` and of the folders under it, as a list for `IN`.
    fn push_folder_ids(sql: &mut QueryBuilder<Sqlite>, library: &str, path: &str) {
        sql.push("(SELECT id FROM name_folders WHERE ");
        Self::push_range(sql, library, path);
        sql.push(")");
    }

    /// Appends the condition that a folder or a record is at `path` of the Library or under it.
    fn push_range(sql: &mut QueryBuilder<Sqlite>, library: &str, path: &str) {
        sql.push("library_id = ").push_bind(library);
        PathRange::of(path).push_at_or_under(sql, "path");
    }
}
