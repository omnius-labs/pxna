use std::{path::Path, time::Duration};

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool};

use omnius_core_migration::sqlite::{MigrationRequest, SqliteMigrator};

use crate::prelude::*;

/// What the cache knows of one extracted file.
pub struct ExtractedEntry<'a> {
    pub key: &'a str,
    pub archive_identity: &'a str,
    pub inner_path: &'a str,
    pub size: u64,
    pub last_accessed: i64,
}

/// The index of the extracted files. Only `ExtractionCache` calls it, and it keeps the files in step with the rows.
///
/// A key is the text that is stored, because a damaged row can hold one that is not an `EntryCacheKey`.
pub struct ExtractionCacheRepo {
    pub(super) db: SqlitePool,
}

impl ExtractionCacheRepo {
    pub async fn open(file: &Path) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(file)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(Duration::from_secs(10));
        let db = SqlitePool::connect_with(options).await?;
        SqliteMigrator::migrate(&db, Self::migrations()).await?;
        Ok(Self { db })
    }

    /// The archive identity and the inner path that the key was stored with.
    pub async fn origin(&self, key: &str) -> Result<Option<(String, String)>> {
        let origin = sqlx::query_as("SELECT archive_identity, inner_path FROM entries WHERE key = ?1")
            .bind(key)
            .fetch_optional(&self.db)
            .await?;
        Ok(origin)
    }

    pub async fn keys(&self) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar("SELECT key FROM entries").fetch_all(&self.db).await?)
    }

    /// The key and the size of every entry, the one used longest ago first.
    pub async fn sizes_by_last_access(&self) -> Result<Vec<(String, u64)>> {
        let rows: Vec<(String, i64)> = sqlx::query_as("SELECT key, size FROM entries ORDER BY last_accessed ASC").fetch_all(&self.db).await?;
        Ok(rows.into_iter().map(|(key, size)| (key, size as u64)).collect())
    }

    pub async fn total_size(&self) -> Result<u64> {
        let total: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(size), 0) FROM entries").fetch_one(&self.db).await?;
        Ok(total as u64)
    }

    /// The largest `last_accessed`, 0 when there is no entry.
    pub async fn latest_access(&self) -> Result<i64> {
        Ok(sqlx::query_scalar("SELECT COALESCE(MAX(last_accessed), 0) FROM entries").fetch_one(&self.db).await?)
    }

    /// Stores the entry in place of one with the same key.
    pub async fn put(&self, entry: ExtractedEntry<'_>) -> Result<()> {
        sqlx::query(
            r#"
INSERT OR REPLACE INTO entries (key, archive_identity, inner_path, size, last_accessed)
VALUES (?1, ?2, ?3, ?4, ?5)
"#,
        )
        .bind(entry.key)
        .bind(entry.archive_identity)
        .bind(entry.inner_path)
        .bind(entry.size as i64)
        .bind(entry.last_accessed)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub async fn set_last_accessed(&self, key: &str, last_accessed: i64) -> Result<()> {
        sqlx::query("UPDATE entries SET last_accessed = ?2 WHERE key = ?1")
            .bind(key)
            .bind(last_accessed)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn delete(&self, key: &str) -> Result<()> {
        sqlx::query("DELETE FROM entries WHERE key = ?1").bind(key).execute(&self.db).await?;
        Ok(())
    }

    fn migrations() -> Vec<MigrationRequest> {
        vec![MigrationRequest {
            name: "2026-09-23_archive_extraction_cache_init".to_string(),
            queries: r#"
CREATE TABLE IF NOT EXISTS entries (
    key TEXT NOT NULL PRIMARY KEY,
    archive_identity TEXT NOT NULL,
    inner_path TEXT NOT NULL,
    size INTEGER NOT NULL,
    last_accessed INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS index_entries_last_accessed ON entries(last_accessed);
"#
            .to_string(),
        }]
    }
}
