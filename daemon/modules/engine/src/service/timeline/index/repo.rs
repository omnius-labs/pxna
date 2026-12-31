use std::{collections::HashMap, path::Path};

use jiff::Timestamp;
use sqlx::{
    QueryBuilder, Row as _, Sqlite, SqlitePool, Transaction,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteRow},
};

use omnius_core_migration::sqlite::SqliteMigrator;

use crate::{
    prelude::*,
    service::{
        path_range::PathRange,
        timeline::{TimelineBatch, TimelineCursor, TimelineDate, TimelineFileVersion, TimelineKind, TimelineListedRow, TimelineRow, reading::TimelineSource},
    },
};
use schema::TimelineSchema;

mod schema;

const DATABASE_FILE_NAME: &str = "index.db";
/// How many values one statement lists, well below the limit of SQLite.
const CHUNK: usize = 500;
/// The columns that `listed_row` and `timeline_row` read.
const COLUMNS: &str = "library_id, path, file_path, kind, date, date_source, date_instant, size, modified_ns, readonly";
/// The value of `archive_identity` for `TimelineFileVersion::UnfinishedArchive`. No archive has it as its identity.
const UNFINISHED: &str = "";

/// Which rows of the sequence are read, from the ones nearest to the position.
#[derive(Debug, Clone, Copy)]
pub enum RowSide<'a> {
    /// The newest rows, newest first.
    Newest,
    /// The rows after the cursor, newest first.
    OlderThan(&'a TimelineCursor),
    /// The rows dated before `YYYY-MM-DDTHH:MM:SS`, newest first.
    OlderThanDate(&'a str),
    /// The rows before the cursor, oldest first.
    NewerThan(&'a TimelineCursor),
}

/// An Entry whose timeline date was obtained from an instant.
#[derive(Debug, Clone)]
pub struct DatedEntry {
    pub library: String,
    pub path: String,
    pub date: TimelineDate,
}

/// The tables of the timeline index: the Entries, the local files they belong to, the counts per month, and the state of aggregation.
///
/// Only `TimelineIndex` calls it.
pub struct TimelineRepo {
    db: SqlitePool,
}

impl TimelineRepo {
    pub async fn open(dir: &Path) -> Result<Self> {
        tokio::fs::create_dir_all(dir).await?;
        let options = SqliteConnectOptions::new()
            .filename(dir.join(DATABASE_FILE_NAME))
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(std::time::Duration::from_secs(30));
        let db = SqlitePool::connect_with(options).await?;
        SqliteMigrator::migrate(&db, TimelineSchema::migrations()).await?;
        for trigger in TimelineSchema::TRIGGERS {
            sqlx::query(sqlx::AssertSqlSafe(*trigger)).execute(&db).await?;
        }
        Ok(Self { db })
    }

    /// Begins a transaction that writes.
    ///
    /// Aggregations of several Libraries write to the index at once, so the write lock is taken from the start. A transaction that began by reading
    /// would fail with `SQLITE_BUSY`, without waiting, when it turns to writing after another one wrote, and stop the aggregation of its Library.
    async fn begin(&self) -> Result<Transaction<'static, Sqlite>> {
        Ok(self.db.begin_with("BEGIN IMMEDIATE").await?)
    }

    // ---- State of aggregation ----

    pub async fn generation(&self, library: &str) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar("SELECT generation FROM timeline_scans WHERE library_id = ?")
            .bind(library)
            .fetch_optional(&self.db)
            .await?)
    }

    /// Advances the generation and returns it.
    pub async fn begin_scan(&self, library: &str) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO timeline_scans (library_id, generation) VALUES (?, 1) ON CONFLICT (library_id) DO UPDATE SET generation = generation + 1 RETURNING generation",
        )
        .bind(library)
        .fetch_one(&self.db)
        .await?)
    }

    pub async fn complete_scan(&self, library: &str, at: Timestamp) -> Result<()> {
        sqlx::query("UPDATE timeline_scans SET completed_at = ? WHERE library_id = ?")
            .bind(i64::try_from(at.as_nanosecond()).ok())
            .bind(library)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn completed_at(&self, library: &str) -> Result<Option<Timestamp>> {
        let completed: Option<Option<i64>> = sqlx::query_scalar("SELECT completed_at FROM timeline_scans WHERE library_id = ?")
            .bind(library)
            .fetch_optional(&self.db)
            .await?;
        Ok(completed.flatten().and_then(Self::timestamp))
    }

    // ---- Files ----

    pub async fn has_files(&self, library: &str) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM timeline_files WHERE library_id = ?)")
            .bind(library)
            .fetch_one(&self.db)
            .await?)
    }

    /// The recorded versions of the files at `paths`. A file without a row is not in the result.
    pub async fn versions(&self, library: &str, paths: &[String]) -> Result<HashMap<String, TimelineFileVersion>> {
        let mut versions = HashMap::with_capacity(paths.len());
        for chunk in paths.chunks(CHUNK) {
            let mut sql = QueryBuilder::<Sqlite>::new("SELECT path, size, modified_ns, archive_identity FROM timeline_files WHERE library_id = ");
            sql.push_bind(library);
            Self::push_in(&mut sql, " AND path", chunk);
            for row in sql.build().fetch_all(&self.db).await? {
                if let Some(version) = Self::version(&row)? {
                    versions.insert(row.try_get("path")?, version);
                }
            }
        }
        Ok(versions)
    }

    /// Records the identity of an archive that was read to the end. An archive that was not stays unfinished.
    pub async fn set_archive_identity(&self, library: &str, path: &str, identity: &str) -> Result<()> {
        sqlx::query("UPDATE timeline_files SET archive_identity = ? WHERE library_id = ? AND path = ? AND archive_identity IS NOT NULL AND archive_identity <> ?")
            .bind(identity)
            .bind(library)
            .bind(path)
            .bind(UNFINISHED)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    // ---- Changes of rows ----

    /// Writes the batch in one transaction.
    ///
    /// The generation recorded is the later of `generation` and the current one, so that a range aggregation that writes with an old generation
    /// does not take a row's generation back, and the sweep of a full aggregation does not delete it.
    pub async fn apply(&self, library: &str, generation: i64, batch: &TimelineBatch) -> Result<()> {
        let mut tx = self.begin().await?;
        let current: Option<i64> = sqlx::query_scalar("SELECT generation FROM timeline_scans WHERE library_id = ?")
            .bind(library)
            .fetch_optional(&mut *tx)
            .await?;
        let generation = generation.max(current.unwrap_or(0));
        for chunk in batch.touched.chunks(CHUNK) {
            let mut sql = QueryBuilder::<Sqlite>::new("UPDATE timeline_files SET generation = ");
            sql.push_bind(generation).push(" WHERE library_id = ").push_bind(library);
            Self::push_in(&mut sql, " AND path", chunk);
            sql.build().execute(&mut *tx).await?;
        }
        for path in &batch.replaced {
            sqlx::query("DELETE FROM timeline_entries WHERE library_id = ? AND file_path = ?")
                .bind(library)
                .bind(path)
                .execute(&mut *tx)
                .await?;
        }
        for (path, version) in &batch.files {
            Self::upsert_file(&mut tx, library, path, version, generation).await?;
        }
        for row in &batch.rows {
            Self::upsert_row(&mut tx, library, row).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    async fn upsert_file(tx: &mut Transaction<'_, Sqlite>, library: &str, path: &str, version: &TimelineFileVersion, generation: i64) -> Result<()> {
        let (size, modified_ns, identity) = match version {
            TimelineFileVersion::Media { size, modified_ns } => (Some(i64::try_from(*size)?), Some(*modified_ns), None),
            TimelineFileVersion::Archive(identity) => (None, None, Some(identity.as_str())),
            TimelineFileVersion::UnfinishedArchive => (None, None, Some(UNFINISHED)),
        };
        sqlx::query(
            r#"
INSERT INTO timeline_files (library_id, path, size, modified_ns, archive_identity, generation) VALUES (?, ?, ?, ?, ?, ?)
ON CONFLICT (library_id, path) DO UPDATE SET
    size = excluded.size, modified_ns = excluded.modified_ns, archive_identity = excluded.archive_identity, generation = excluded.generation
"#,
        )
        .bind(library)
        .bind(path)
        .bind(size)
        .bind(modified_ns)
        .bind(identity)
        .bind(generation)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    async fn upsert_row(tx: &mut Transaction<'_, Sqlite>, library: &str, row: &TimelineRow) -> Result<()> {
        sqlx::query(
            r#"
INSERT INTO timeline_entries (library_id, path, file_path, kind, date, date_source, date_instant, size, modified_ns, readonly)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
ON CONFLICT (library_id, path) DO UPDATE SET
    file_path = excluded.file_path, kind = excluded.kind, date = excluded.date, date_source = excluded.date_source,
    date_instant = excluded.date_instant, size = excluded.size, modified_ns = excluded.modified_ns, readonly = excluded.readonly
"#,
        )
        .bind(library)
        .bind(&row.path)
        .bind(&row.file_path)
        .bind(row.kind.as_str())
        .bind(row.date.text())
        .bind(row.date.source.as_str())
        .bind(row.date.instant_nanos())
        .bind(i64::try_from(row.size)?)
        .bind(row.modified.and_then(|time| i64::try_from(time.as_nanosecond()).ok()))
        .bind(row.readonly)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    /// Deletes the rows of the files at `path` and under it, and of the Entries that belong to them.
    pub async fn remove(&self, library: &str, path: &str) -> Result<()> {
        let mut tx = self.begin().await?;
        Self::remove_range(&mut tx, library, &PathRange::of(path)).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn remove_range(tx: &mut Transaction<'_, Sqlite>, library: &str, range: &PathRange) -> Result<()> {
        for (table, column) in [("timeline_entries", "file_path"), ("timeline_files", "path")] {
            let mut sql = QueryBuilder::<Sqlite>::new(format!("DELETE FROM {table} WHERE library_id = "));
            sql.push_bind(library);
            range.push_at_or_under(&mut sql, column);
            sql.build().execute(&mut **tx).await?;
        }
        Ok(())
    }

    /// Moves the rows at `src` and under it to `dst`, after deleting the rows that are left at `dst`, and returns the paths of the moved archives
    /// that were read to the end.
    ///
    /// The moved files are unconfirmed until an aggregation records a generation for them: they get the generation `-(N + 1)`, where N is the
    /// generation at the time of the move (see `sweep`).
    pub async fn rename(&self, library: &str, src: &str, dst: &str) -> Result<Vec<String>> {
        let (src_range, dst_range) = (PathRange::of(src), PathRange::of(dst));
        let (Some(src), Some(dst)) = (src_range.path(), dst_range.path()) else {
            return Err(Error::new(ErrorKind::InvalidInput).with_public_message("cannot rename the library root"));
        };
        // The position, counting from 1, where the part of a path after `src` begins.
        let rest = i64::try_from(src.chars().count() + 1)?;
        let mut tx = self.begin().await?;
        Self::remove_range(&mut tx, library, &dst_range).await?;

        let mut sql = QueryBuilder::<Sqlite>::new("UPDATE timeline_files SET path = ");
        sql.push_bind(dst).push(" || substr(path, ").push_bind(rest);
        sql.push("), generation = -(COALESCE((SELECT generation FROM timeline_scans WHERE library_id = ")
            .push_bind(library);
        sql.push("), 0) + 1) WHERE library_id = ").push_bind(library);
        src_range.push_at_or_under(&mut sql, "path");
        sql.build().execute(&mut *tx).await?;

        let mut sql = QueryBuilder::<Sqlite>::new("UPDATE timeline_entries SET path = ");
        sql.push_bind(dst).push(" || substr(path, ").push_bind(rest);
        sql.push("), file_path = ").push_bind(dst).push(" || substr(file_path, ").push_bind(rest);
        sql.push(") WHERE library_id = ").push_bind(library);
        src_range.push_at_or_under(&mut sql, "file_path");
        sql.build().execute(&mut *tx).await?;

        let mut sql = QueryBuilder::<Sqlite>::new("SELECT path FROM timeline_files WHERE archive_identity IS NOT NULL AND archive_identity <> ");
        sql.push_bind(UNFINISHED).push(" AND library_id = ").push_bind(library);
        dst_range.push_at_or_under(&mut sql, "path");
        let archives = sql.build_query_scalar().fetch_all(&mut *tx).await?;
        tx.commit().await?;
        Ok(archives)
    }

    /// Deletes the rows of the files in `scope` that no aggregation of `generation` or later has seen, and of the Entries that belong to them.
    ///
    /// A negative generation `-(N + 1)` is that of a file moved at generation N and not confirmed since. A full aggregation deletes only those moved
    /// before it began, whose N is below `generation`, and keeps those moved while it runs. A range aggregation (`scoped`) is the one that confirms
    /// the files in its range, so it also deletes those moved by the time it began, whose N is `generation`.
    pub async fn sweep(&self, library: &str, scope: &str, generation: i64, scoped: bool) -> Result<()> {
        let range = PathRange::of(scope);
        let moved_before = if scoped { generation + 1 } else { generation };
        let push_stale = |sql: &mut QueryBuilder<Sqlite>| {
            sql.push("library_id = ").push_bind(library);
            sql.push(" AND ((generation >= 0 AND generation < ").push_bind(generation);
            sql.push(") OR (generation < 0 AND -generation - 1 < ").push_bind(moved_before).push("))");
            range.push_at_or_under(sql, "path");
        };
        let mut tx = self.begin().await?;

        let mut sql = QueryBuilder::<Sqlite>::new("DELETE FROM timeline_entries WHERE library_id = ");
        sql.push_bind(library).push(" AND file_path IN (SELECT path FROM timeline_files WHERE ");
        push_stale(&mut sql);
        sql.push(")").build().execute(&mut *tx).await?;

        let mut sql = QueryBuilder::<Sqlite>::new("DELETE FROM timeline_files WHERE ");
        push_stale(&mut sql);
        sql.build().execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    // ---- Date rules and time zone ----

    /// The date rules that the rows were read with, if they were recorded.
    pub async fn date_rules(&self) -> Result<Option<String>> {
        self.setting("date_rules").await
    }

    /// Records the date rules, and with `clear` deletes the rows of every Library in the same transaction.
    pub async fn set_date_rules(&self, rules: &str, clear: bool) -> Result<()> {
        let mut tx = self.begin().await?;
        if clear {
            for statement in [
                "DELETE FROM timeline_entries",
                "DELETE FROM timeline_files",
                "DELETE FROM timeline_months",
                "UPDATE timeline_scans SET completed_at = NULL",
            ] {
                sqlx::query(statement).execute(&mut *tx).await?;
            }
        }
        Self::write_setting(&mut tx, "date_rules", rules).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The name of the time zone that the timeline dates are in, if it was recorded.
    pub async fn time_zone(&self) -> Result<Option<String>> {
        self.setting("time_zone").await
    }

    pub async fn set_time_zone(&self, name: &str) -> Result<()> {
        let mut tx = self.begin().await?;
        Self::write_setting(&mut tx, "time_zone", name).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The Entries whose date was obtained from an instant, after the Entry `after`, in the order of Library id and path, at most `limit`.
    pub async fn dates_with_instant(&self, after: Option<&DatedEntry>, limit: usize) -> Result<Vec<DatedEntry>> {
        let mut sql = QueryBuilder::<Sqlite>::new("SELECT library_id, path, date, date_source, date_instant FROM timeline_entries WHERE date_instant IS NOT NULL");
        if let Some(after) = after {
            sql.push(" AND (library_id > ").push_bind(after.library.as_str());
            sql.push(" OR (library_id = ").push_bind(after.library.as_str());
            sql.push(" AND path > ").push_bind(after.path.as_str()).push("))");
        }
        sql.push(" ORDER BY library_id, path LIMIT ").push_bind(i64::try_from(limit)?);
        let rows = sql.build().fetch_all(&self.db).await?;
        rows.iter()
            .map(|row| {
                Ok(DatedEntry {
                    library: row.try_get("library_id")?,
                    path: row.try_get("path")?,
                    date: Self::date(row)?,
                })
            })
            .collect()
    }

    /// Replaces the timeline dates of the Entries in one transaction.
    pub async fn update_dates(&self, entries: &[DatedEntry]) -> Result<()> {
        let mut tx = self.begin().await?;
        for entry in entries {
            sqlx::query("UPDATE timeline_entries SET date = ? WHERE library_id = ? AND path = ?")
                .bind(entry.date.text())
                .bind(&entry.library)
                .bind(&entry.path)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    async fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(sqlx::query_scalar("SELECT value FROM timeline_settings WHERE key = ?")
            .bind(key)
            .fetch_optional(&self.db)
            .await?)
    }

    async fn write_setting(tx: &mut Transaction<'_, Sqlite>, key: &str, value: &str) -> Result<()> {
        sqlx::query("INSERT INTO timeline_settings (key, value) VALUES (?, ?) ON CONFLICT (key) DO UPDATE SET value = excluded.value")
            .bind(key)
            .bind(value)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    // ---- Reading ----

    /// The rows of `source` on `side`, nearest to its position first, at most `limit`. The exclusion patterns of the source are not applied.
    pub async fn rows(&self, source: &TimelineSource, side: RowSide<'_>, limit: usize) -> Result<Vec<TimelineListedRow>> {
        let mut sql = QueryBuilder::<Sqlite>::new(format!("SELECT {COLUMNS} FROM timeline_entries WHERE "));
        Self::push_source(&mut sql, source);
        match side {
            RowSide::Newest => {}
            RowSide::OlderThan(cursor) => Self::push_beyond(&mut sql, cursor, "<", ">"),
            RowSide::OlderThanDate(date) => {
                sql.push(" AND date < ").push_bind(date);
            }
            RowSide::NewerThan(cursor) => Self::push_beyond(&mut sql, cursor, ">", "<"),
        }
        // Both orders are those of the index `timeline_entries_date`, read forward and backward.
        sql.push(match side {
            RowSide::NewerThan(_) => " ORDER BY date ASC, library_id DESC, path DESC",
            RowSide::Newest | RowSide::OlderThan(_) | RowSide::OlderThanDate(_) => " ORDER BY date DESC, library_id ASC, path ASC",
        });
        sql.push(" LIMIT ").push_bind(i64::try_from(limit)?);
        let rows = sql.build().fetch_all(&self.db).await?;
        rows.iter().map(Self::listed_row).collect()
    }

    /// The row at `path` of `library` when `source` reads it. The exclusion patterns of the source are not applied.
    pub async fn row(&self, source: &TimelineSource, library: &str, path: &str) -> Result<Option<TimelineListedRow>> {
        let mut sql = QueryBuilder::<Sqlite>::new(format!("SELECT {COLUMNS} FROM timeline_entries WHERE "));
        Self::push_source(&mut sql, source);
        sql.push(" AND library_id = ").push_bind(library).push(" AND path = ").push_bind(path);
        let row = sql.build().fetch_optional(&self.db).await?;
        row.as_ref().map(Self::listed_row).transpose()
    }

    /// The rows of `paths` in `library`. A path without a row is not in the result.
    pub async fn rows_of(&self, library: &str, paths: &[String]) -> Result<Vec<TimelineRow>> {
        let mut found = Vec::with_capacity(paths.len());
        for chunk in paths.chunks(CHUNK) {
            let mut sql = QueryBuilder::<Sqlite>::new(format!("SELECT {COLUMNS} FROM timeline_entries WHERE library_id = "));
            sql.push_bind(library);
            Self::push_in(&mut sql, " AND path", chunk);
            for row in sql.build().fetch_all(&self.db).await? {
                found.push(Self::timeline_row(&row)?);
            }
        }
        Ok(found)
    }

    /// The counts held for the Libraries of `source` in each month, of its kind and of whether it reads the insides of archives.
    pub async fn held_month_counts(&self, source: &TimelineSource) -> Result<Vec<(String, u64)>> {
        let mut sql = QueryBuilder::<Sqlite>::new("SELECT month, SUM(count) AS count FROM timeline_months WHERE count > 0");
        Self::push_in(&mut sql, " AND library_id", &source.libraries);
        if let Some(kind) = source.kind {
            sql.push(" AND kind = ").push_bind(kind.as_str());
        }
        if source.outside_only {
            sql.push(" AND inside_archive = 0");
        }
        sql.push(" GROUP BY month");
        self.month_counts(sql).await
    }

    /// The number of rows of `source` in each month, counted from the rows. The exclusion patterns of the source are not applied.
    pub async fn counted_month_counts(&self, source: &TimelineSource) -> Result<Vec<(String, u64)>> {
        let mut sql = QueryBuilder::<Sqlite>::new("SELECT substr(date, 1, 7) AS month, COUNT(*) AS count FROM timeline_entries WHERE ");
        Self::push_source(&mut sql, source);
        sql.push(" GROUP BY substr(date, 1, 7)");
        self.month_counts(sql).await
    }

    async fn month_counts(&self, mut sql: QueryBuilder<Sqlite>) -> Result<Vec<(String, u64)>> {
        let rows = sql.build().fetch_all(&self.db).await?;
        rows.iter()
            .map(|row| Ok((row.try_get("month")?, u64::try_from(row.try_get::<i64, _>("count")?)?)))
            .collect()
    }

    /// The month, the Library, and the path of every row of `source`. The exclusion patterns of the source are not applied.
    pub async fn months_of_rows(&self, source: &TimelineSource) -> Result<Vec<(String, String, String)>> {
        let mut sql = QueryBuilder::<Sqlite>::new("SELECT substr(date, 1, 7), library_id, path FROM timeline_entries WHERE ");
        Self::push_source(&mut sql, source);
        Ok(sql.build_query_as().fetch_all(&self.db).await?)
    }

    // ---- Conditions ----

    /// Appends the condition on the rows that `source` reads.
    fn push_source(sql: &mut QueryBuilder<Sqlite>, source: &TimelineSource) {
        Self::push_in(sql, "library_id", &source.libraries);
        source.range.push_under(sql, "path");
        if let Some(from) = source.direct_from {
            sql.push(" AND instr(substr(path, ").push_bind(from).push("), '/') = 0");
        }
        if source.outside_only {
            sql.push(" AND path = file_path");
        }
        if let Some(kind) = source.kind {
            sql.push(" AND kind = ").push_bind(kind.as_str());
        }
    }

    /// Appends the condition that a row is on one side of `cursor`, given by how its date and, for the same date, its Library and path compare.
    fn push_beyond(sql: &mut QueryBuilder<Sqlite>, cursor: &TimelineCursor, date: &str, tie: &str) {
        sql.push(format_args!(" AND (date {date} ")).push_bind(cursor.date.as_str());
        sql.push(" OR (date = ").push_bind(cursor.date.as_str());
        sql.push(format_args!(" AND (library_id, path) {tie} (")).push_bind(cursor.library.as_str());
        sql.push(", ").push_bind(cursor.path.as_str()).push(")))");
    }

    fn push_in(sql: &mut QueryBuilder<Sqlite>, column: &str, values: &[String]) {
        sql.push(format_args!("{column} IN ("));
        let mut list = sql.separated(", ");
        for value in values {
            list.push_bind(value.as_str());
        }
        sql.push(")");
    }

    // ---- Conversion of rows ----

    fn listed_row(row: &SqliteRow) -> Result<TimelineListedRow> {
        Ok(TimelineListedRow {
            library: row.try_get("library_id")?,
            row: Self::timeline_row(row)?,
        })
    }

    fn timeline_row(row: &SqliteRow) -> Result<TimelineRow> {
        Ok(TimelineRow {
            path: row.try_get("path")?,
            file_path: row.try_get("file_path")?,
            kind: TimelineKind::parse(row.try_get("kind")?)?,
            date: Self::date(row)?,
            size: u64::try_from(row.try_get::<i64, _>("size")?)?,
            modified: row.try_get::<Option<i64>, _>("modified_ns")?.and_then(Self::timestamp),
            readonly: row.try_get("readonly")?,
        })
    }

    fn date(row: &SqliteRow) -> Result<TimelineDate> {
        TimelineDate::parse(row.try_get("date")?, row.try_get("date_source")?, row.try_get("date_instant")?)
    }

    /// The version of a row of `timeline_files`, or none when it has neither an identity nor both a size and a modification time.
    fn version(row: &SqliteRow) -> Result<Option<TimelineFileVersion>> {
        let identity: Option<String> = row.try_get("archive_identity")?;
        let size: Option<i64> = row.try_get("size")?;
        let modified_ns: Option<i64> = row.try_get("modified_ns")?;
        Ok(match (identity, size, modified_ns) {
            (Some(identity), _, _) if identity == UNFINISHED => Some(TimelineFileVersion::UnfinishedArchive),
            (Some(identity), _, _) => Some(TimelineFileVersion::Archive(identity)),
            (None, Some(size), Some(modified_ns)) => Some(TimelineFileVersion::Media {
                size: u64::try_from(size)?,
                modified_ns,
            }),
            _ => None,
        })
    }

    fn timestamp(nanos: i64) -> Option<Timestamp> {
        Timestamp::from_nanosecond(i128::from(nanos)).ok()
    }
}

#[cfg(test)]
mod tests {
    use testresult::TestResult;

    use crate::service::timeline::{TimelineDateSource, TimelineLocation, TimelineReading};

    use super::*;

    fn row(path: &str, file_path: &str, date: &str) -> TimelineRow {
        TimelineRow {
            path: path.to_string(),
            file_path: file_path.to_string(),
            kind: TimelineKind::Image,
            date: TimelineDate::from_exif(date).unwrap(),
            size: 1,
            modified: None,
            readonly: false,
        }
    }

    fn video(path: &str, file_path: &str, date: &str) -> TimelineRow {
        TimelineRow {
            kind: TimelineKind::Video,
            ..row(path, file_path, date)
        }
    }

    fn media(size: u64) -> TimelineFileVersion {
        TimelineFileVersion::Media { size, modified_ns: 1 }
    }

    async fn open(dir: &tempfile::TempDir) -> Result<TimelineRepo> {
        TimelineRepo::open(dir.path()).await
    }

    async fn insert(repo: &TimelineRepo, rows: &[TimelineRow]) -> Result<()> {
        insert_into(repo, "lib", rows).await
    }

    async fn insert_into(repo: &TimelineRepo, library: &str, rows: &[TimelineRow]) -> Result<()> {
        let mut batch = TimelineBatch::default();
        for row in rows {
            if !batch.files.iter().any(|(path, _)| path == &row.file_path) {
                batch.replaced.push(row.file_path.clone());
                batch.files.push((row.file_path.clone(), media(1)));
            }
            batch.rows.push(row.clone());
        }
        repo.apply(library, 1, &batch).await
    }

    /// Every row of the Libraries, of both kinds, the insides of archives included.
    fn whole(libraries: &[&str]) -> TimelineSource {
        let locations = libraries.iter().map(|library| TimelineLocation::new(library, "/", false)).collect();
        TimelineReading::new(locations, true, true, vec![]).sources().unwrap().remove(0)
    }

    async fn rows(repo: &TimelineRepo) -> Result<Vec<TimelineListedRow>> {
        repo.rows(&whole(&["lib"]), RowSide::Newest, 100).await
    }

    async fn paths(repo: &TimelineRepo) -> Result<Vec<String>> {
        Ok(rows(repo).await?.into_iter().map(|listed| listed.row.path).collect())
    }

    /// The counts held for the Libraries, oldest month first.
    async fn month_counts(repo: &TimelineRepo, libraries: &[&str]) -> Result<Vec<(String, u64)>> {
        let mut counts = repo.held_month_counts(&whole(libraries)).await?;
        counts.sort();
        Ok(counts)
    }

    #[tokio::test]
    async fn rename_moves_rows_and_reports_archives() -> TestResult {
        let dir = tempfile::tempdir()?;
        let repo = open(&dir).await?;
        insert(
            &repo,
            &[
                row("/old/a.jpg", "/old/a.jpg", "2024-01-01T00:00:00"),
                row("/old/x.zip/b.jpg", "/old/x.zip", "2024-01-02T00:00:00"),
                row("/older.jpg", "/older.jpg", "2024-01-03T00:00:00"),
            ],
        )
        .await?;
        let batch = TimelineBatch {
            replaced: vec!["/old/x.zip".to_string()],
            files: vec![("/old/x.zip".to_string(), TimelineFileVersion::Archive("id".to_string()))],
            rows: vec![row("/old/x.zip/b.jpg", "/old/x.zip", "2024-01-02T00:00:00")],
            ..Default::default()
        };
        repo.apply("lib", 1, &batch).await?;

        let archives = repo.rename("lib", "/old", "/new").await?;
        assert_eq!(archives, ["/new/x.zip"]);
        let rows = rows(&repo).await?;
        assert_eq!(paths(&repo).await?, ["/older.jpg", "/new/x.zip/b.jpg", "/new/a.jpg"], "`/older` is outside the range");
        assert_eq!(rows[1].row.file_path, "/new/x.zip");
        assert_eq!(rows[1].row.date.source, TimelineDateSource::Exif, "the date is not read again");

        // A moved row is unconfirmed, so the sweep removes it unless the range aggregation touches it.
        let batch = TimelineBatch {
            touched: vec!["/new/a.jpg".to_string()],
            ..Default::default()
        };
        repo.apply("lib", 5, &batch).await?;
        repo.sweep("lib", "/new", 5, true).await?;
        assert_eq!(paths(&repo).await?, ["/older.jpg", "/new/a.jpg"]);
        assert_eq!(month_counts(&repo, &["lib"]).await?, [("2024-01".to_string(), 2)]);
        Ok(())
    }

    /// Concurrency: a range aggregation that started earlier must not make a row look unseen by a later full one.
    #[tokio::test]
    async fn a_stale_generation_does_not_make_rows_sweepable() -> TestResult {
        let dir = tempfile::tempdir()?;
        let repo = open(&dir).await?;
        let first = repo.begin_scan("lib").await?;
        assert_eq!(first, 1);
        // A range aggregation that still has generation 0 writes after a full one started, and the row gets the current generation.
        insert(&repo, &[row("/late.jpg", "/late.jpg", "2024-01-01T00:00:00")]).await?;
        let second = repo.begin_scan("lib").await?;
        let batch = TimelineBatch {
            files: vec![("/late.jpg".to_string(), media(1))],
            rows: vec![row("/late.jpg", "/late.jpg", "2024-01-01T00:00:00")],
            replaced: vec!["/late.jpg".to_string()],
            ..Default::default()
        };
        repo.apply("lib", first, &batch).await?;
        repo.sweep("lib", "/", second, false).await?;
        assert_eq!(paths(&repo).await?, ["/late.jpg"]);
        Ok(())
    }

    /// Concurrency: a move during a full aggregation must not lose the row.
    #[tokio::test]
    async fn renamed_rows_survive_a_full_sweep_started_before_and_die_in_the_scoped_one() -> TestResult {
        let dir = tempfile::tempdir()?;
        let repo = open(&dir).await?;
        insert(&repo, &[row("/a.jpg", "/a.jpg", "2024-01-01T00:00:00")]).await?;
        let scan = repo.begin_scan("lib").await?;
        // The move comes after the full aggregation has read the destination.
        repo.rename("lib", "/a.jpg", "/b.jpg").await?;
        repo.sweep("lib", "/", scan, false).await?;
        assert_eq!(paths(&repo).await?, ["/b.jpg"], "the full sweep keeps a row moved during the aggregation");
        assert_eq!(month_counts(&repo, &["lib"]).await?, [("2024-01".to_string(), 1)]);

        // A row that the range aggregation did not touch goes, because its new name is not one the timeline takes.
        repo.sweep("lib", "/b.jpg", scan, true).await?;
        assert!(paths(&repo).await?.is_empty());

        // The next full aggregation removes a row that was moved before it and never confirmed.
        insert(&repo, &[row("/c.jpg", "/c.jpg", "2024-01-01T00:00:00")]).await?;
        repo.rename("lib", "/c.jpg", "/d.jpg").await?;
        let next = repo.begin_scan("lib").await?;
        repo.sweep("lib", "/", next, false).await?;
        assert!(paths(&repo).await?.is_empty());
        Ok(())
    }

    /// Data loss: an interrupted read of an archive must not pass as a finished one.
    #[tokio::test]
    async fn a_partly_published_archive_is_swept_and_read_again() -> TestResult {
        let dir = tempfile::tempdir()?;
        let repo = open(&dir).await?;
        let first = repo.begin_scan("lib").await?;
        // The rows of an archive are published before it is read to the end, and until then its file row says that it is unfinished.
        let partial = TimelineBatch {
            replaced: vec!["/x.zip".to_string()],
            files: vec![("/x.zip".to_string(), TimelineFileVersion::UnfinishedArchive)],
            rows: vec![row("/x.zip/1.jpg", "/x.zip", "2024-01-01T00:00:00")],
            ..Default::default()
        };
        repo.apply("lib", first, &partial).await?;
        let versions = repo.versions("lib", &["/x.zip".to_string()]).await?;
        assert_eq!(versions.get("/x.zip"), Some(&TimelineFileVersion::UnfinishedArchive), "the archive is read again");

        // If the archive is gone after the interruption, the sweep of the next full aggregation removes its Entries and their count in the month.
        let next = repo.begin_scan("lib").await?;
        repo.sweep("lib", "/", next, false).await?;
        assert!(paths(&repo).await?.is_empty());
        assert!(month_counts(&repo, &["lib"]).await?.is_empty());
        Ok(())
    }

    /// Data loss: a rename must not turn an interrupted read into a finished one, or the rest of the archive never appears.
    #[tokio::test]
    async fn renaming_a_partly_published_archive_keeps_it_unfinished() -> TestResult {
        let dir = tempfile::tempdir()?;
        let repo = open(&dir).await?;
        let scan = repo.begin_scan("lib").await?;
        let partial = TimelineBatch {
            replaced: vec!["/x.zip".to_string()],
            files: vec![("/x.zip".to_string(), TimelineFileVersion::UnfinishedArchive)],
            rows: vec![row("/x.zip/1.jpg", "/x.zip", "2024-01-01T00:00:00")],
            ..Default::default()
        };
        repo.apply("lib", scan, &partial).await?;
        let finished = TimelineBatch {
            replaced: vec!["/y.zip".to_string()],
            files: vec![("/y.zip".to_string(), TimelineFileVersion::Archive("done".to_string()))],
            rows: vec![row("/y.zip/1.jpg", "/y.zip", "2024-01-01T00:00:00")],
            ..Default::default()
        };
        repo.apply("lib", scan, &finished).await?;

        // An archive not read to the end gets no new identity, so it stays empty and is read again.
        assert!(repo.rename("lib", "/x.zip", "/x2.zip").await?.is_empty());
        repo.set_archive_identity("lib", "/x2.zip", "new").await?;
        let versions = repo.versions("lib", &["/x2.zip".to_string()]).await?;
        assert_eq!(versions.get("/x2.zip"), Some(&TimelineFileVersion::UnfinishedArchive));
        // An archive read to the end gets the identity of its new path.
        assert_eq!(repo.rename("lib", "/y.zip", "/y2.zip").await?, ["/y2.zip"]);
        Ok(())
    }

    /// The triggers of the counts as they were before the counts were held per kind and inside-archive.
    const OLD_TRIGGERS: &[&str] = &[
        r#"
CREATE TRIGGER timeline_entries_insert AFTER INSERT ON timeline_entries BEGIN
    INSERT OR IGNORE INTO timeline_months (library_id, month, count) VALUES (NEW.library_id, substr(NEW.date, 1, 7), 0);
    UPDATE timeline_months SET count = count + 1 WHERE library_id = NEW.library_id AND month = substr(NEW.date, 1, 7);
END
"#,
        r#"
CREATE TRIGGER timeline_entries_delete AFTER DELETE ON timeline_entries BEGIN
    UPDATE timeline_months SET count = count - 1 WHERE library_id = OLD.library_id AND month = substr(OLD.date, 1, 7);
    DELETE FROM timeline_months WHERE library_id = OLD.library_id AND month = substr(OLD.date, 1, 7) AND count <= 0;
END
"#,
        r#"
CREATE TRIGGER timeline_entries_update AFTER UPDATE OF library_id, date ON timeline_entries
WHEN OLD.library_id <> NEW.library_id OR substr(OLD.date, 1, 7) <> substr(NEW.date, 1, 7) BEGIN
    UPDATE timeline_months SET count = count - 1 WHERE library_id = OLD.library_id AND month = substr(OLD.date, 1, 7);
    DELETE FROM timeline_months WHERE library_id = OLD.library_id AND month = substr(OLD.date, 1, 7) AND count <= 0;
    INSERT OR IGNORE INTO timeline_months (library_id, month, count) VALUES (NEW.library_id, substr(NEW.date, 1, 7), 0);
    UPDATE timeline_months SET count = count + 1 WHERE library_id = NEW.library_id AND month = substr(NEW.date, 1, 7);
END
"#,
    ];

    type MonthCount = (String, String, String, i64, i64);

    /// The counts the index holds, as (library, month, kind, inside-archive, count).
    async fn held_counts(repo: &TimelineRepo) -> Result<Vec<MonthCount>> {
        let rows = sqlx::query("SELECT library_id, month, kind, inside_archive, count FROM timeline_months ORDER BY library_id, month, kind, inside_archive")
            .fetch_all(&repo.db)
            .await?;
        rows.iter()
            .map(|row| {
                Ok((
                    row.try_get("library_id")?,
                    row.try_get("month")?,
                    row.try_get("kind")?,
                    row.try_get("inside_archive")?,
                    row.try_get("count")?,
                ))
            })
            .collect()
    }

    /// The rows counted by Library, month, kind, and whether their path differs from their local file's.
    async fn counted_counts(repo: &TimelineRepo) -> Result<Vec<MonthCount>> {
        let rows = sqlx::query(
            "SELECT library_id, substr(date, 1, 7) AS month, kind, path <> file_path AS inside_archive, COUNT(*) AS count FROM timeline_entries GROUP BY 1, 2, 3, 4 ORDER BY 1, 2, 3, 4",
        )
        .fetch_all(&repo.db)
        .await?;
        rows.iter()
            .map(|row| {
                Ok((
                    row.try_get("library_id")?,
                    row.try_get("month")?,
                    row.try_get("kind")?,
                    row.try_get("inside_archive")?,
                    row.try_get("count")?,
                ))
            })
            .collect()
    }

    async fn assert_counts_equal_rows(repo: &TimelineRepo) -> Result<()> {
        assert_eq!(held_counts(repo).await?, counted_counts(repo).await?);
        Ok(())
    }

    /// Writes one row of Library `lib` as the upsert of aggregation does, without deleting the rows of its local file first.
    async fn upsert(repo: &TimelineRepo, row: TimelineRow) -> Result<()> {
        let mut tx = repo.begin().await?;
        TimelineRepo::upsert_row(&mut tx, "lib", &row).await?;
        tx.commit().await?;
        Ok(())
    }

    fn mixed_rows() -> Vec<TimelineRow> {
        vec![
            row("/a.jpg", "/a.jpg", "2024-01-01T00:00:00"),
            row("/b.jpg", "/b.jpg", "2024-01-02T00:00:00"),
            video("/c.mp4", "/c.mp4", "2024-01-03T00:00:00"),
            row("/x.zip/1.jpg", "/x.zip", "2024-01-04T00:00:00"),
            video("/x.zip/2.mp4", "/x.zip", "2024-02-05T00:00:00"),
            row("/x.zip/3.jpg", "/x.zip", "2024-02-06T00:00:00"),
            row("/d.jpg", "/d.jpg", "2024-02-07T00:00:00"),
        ]
    }

    /// Compatibility: an index written with the old counts is migrated. The test builds that index with SQL.
    #[tokio::test]
    async fn an_index_with_the_old_counts_is_migrated_to_counts_equal_to_the_rows() -> TestResult {
        let dir = tempfile::tempdir()?;
        // An index created by the code before the counts held the kind and inside-archive: the first two migrations and the old triggers.
        let options = SqliteConnectOptions::new()
            .filename(dir.path().join(DATABASE_FILE_NAME))
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal);
        let old = SqlitePool::connect_with(options).await?;
        SqliteMigrator::migrate(&old, TimelineSchema::migrations().into_iter().take(2).collect()).await?;
        for trigger in OLD_TRIGGERS {
            sqlx::query(sqlx::AssertSqlSafe(*trigger)).execute(&old).await?;
        }
        for (library, row) in [("a", mixed_rows()), ("b", vec![row("/e.jpg", "/e.jpg", "2024-02-08T00:00:00")])]
            .into_iter()
            .flat_map(|(library, rows)| rows.into_iter().map(move |row| (library, row)))
        {
            sqlx::query("INSERT INTO timeline_entries (library_id, path, file_path, kind, date, date_source, size, readonly) VALUES (?, ?, ?, ?, ?, 'exif', 1, 0)")
                .bind(library)
                .bind(&row.path)
                .bind(&row.file_path)
                .bind(row.kind.as_str())
                .bind(row.date.text())
                .execute(&old)
                .await?;
        }
        let before: Vec<(String, i64)> = sqlx::query_as("SELECT month, SUM(count) FROM timeline_months GROUP BY month ORDER BY month DESC")
            .fetch_all(&old)
            .await?;
        assert_eq!(before, [("2024-02".to_string(), 4), ("2024-01".to_string(), 4)]);
        old.close().await;

        let repo = TimelineRepo::open(dir.path()).await?;
        assert_counts_equal_rows(&repo).await?;
        assert_eq!(held_counts(&repo).await?.len(), 7, "per Library, month, kind, and inside-archive");
        assert_eq!(
            month_counts(&repo, &["a", "b"]).await?,
            [("2024-01".to_string(), 4), ("2024-02".to_string(), 4)],
            "the months of whole Libraries are what they were before the migration"
        );
        assert_eq!(month_counts(&repo, &["a"]).await?, [("2024-01".to_string(), 4), ("2024-02".to_string(), 3)]);

        // The new triggers replaced the old ones and keep the counts afterwards.
        insert_into(&repo, "a", &[video("/y.zip/1.mp4", "/y.zip", "2024-03-01T00:00:00")]).await?;
        repo.remove("a", "/x.zip").await?;
        assert_counts_equal_rows(&repo).await?;
        let triggers: Vec<String> = sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'trigger' ORDER BY name")
            .fetch_all(&repo.db)
            .await?;
        assert_eq!(triggers, ["timeline_entries_delete", "timeline_entries_insert", "timeline_entries_update"]);

        // Opening it again does not migrate again.
        drop(repo);
        let repo = TimelineRepo::open(dir.path()).await?;
        assert_counts_equal_rows(&repo).await?;
        Ok(())
    }

    /// Data loss: the stored counts must not drift from the rows. The test reads and writes both with SQL.
    #[tokio::test]
    async fn counts_follow_deletes_redating_and_upserts() -> TestResult {
        let dir = tempfile::tempdir()?;
        let repo = open(&dir).await?;
        insert(&repo, &mixed_rows()).await?;

        // Re-dating moves a count to another month, whose count may exist already.
        upsert(&repo, row("/a.jpg", "/a.jpg", "2024-02-20T00:00:00")).await?;
        assert_counts_equal_rows(&repo).await?;
        // An upsert that changes only the kind moves a count to the other kind.
        upsert(&repo, video("/b.jpg", "/b.jpg", "2024-01-02T00:00:00")).await?;
        assert_counts_equal_rows(&repo).await?;
        // An upsert that changes only the local file moves a count between outside and inside an archive, in both directions.
        upsert(&repo, row("/d.jpg", "/d.zip", "2024-02-07T00:00:00")).await?;
        assert_counts_equal_rows(&repo).await?;
        upsert(&repo, row("/x.zip/1.jpg", "/x.zip/1.jpg", "2024-01-04T00:00:00")).await?;
        assert_counts_equal_rows(&repo).await?;
        // Changing the date, kind, and local file at once, and changing nothing, both keep the counts.
        upsert(&repo, video("/c.mp4", "/c.zip", "2023-12-31T23:59:59")).await?;
        upsert(&repo, row("/x.zip/3.jpg", "/x.zip", "2024-02-06T00:00:00")).await?;
        assert_counts_equal_rows(&repo).await?;
        // Rows that a re-read replaces through the batch are counted too.
        insert(&repo, &[row("/a.jpg", "/a.jpg", "2024-01-20T00:00:00"), video("/b.jpg", "/b.jpg", "2024-03-02T00:00:00")]).await?;
        assert_counts_equal_rows(&repo).await?;

        // A rename keeps the Library, month, kind, and inside-archive of every row, and a Library change moves its rows.
        repo.rename("lib", "/x.zip", "/z.zip").await?;
        assert_counts_equal_rows(&repo).await?;
        sqlx::query("UPDATE timeline_entries SET library_id = 'other' WHERE path = '/e.jpg' OR path = '/a.jpg'")
            .execute(&repo.db)
            .await?;
        assert_counts_equal_rows(&repo).await?;

        // A replaced archive and removed paths take their counts away, and a count that reaches 0 leaves no row.
        let batch = TimelineBatch {
            replaced: vec!["/z.zip".to_string()],
            files: vec![("/z.zip".to_string(), TimelineFileVersion::Archive("id".to_string()))],
            rows: vec![video("/z.zip/9.mp4", "/z.zip", "2022-05-05T00:00:00")],
            ..Default::default()
        };
        repo.apply("lib", 1, &batch).await?;
        repo.remove("lib", "/b.jpg").await?;
        assert_counts_equal_rows(&repo).await?;
        assert!(held_counts(&repo).await?.iter().all(|count| count.4 > 0));
        repo.remove("lib", "/").await?;
        assert_counts_equal_rows(&repo).await?;
        Ok(())
    }
}
