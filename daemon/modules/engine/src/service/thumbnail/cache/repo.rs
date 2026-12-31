use std::{path::Path, time::Duration};

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqliteSynchronous};

use omnius_core_migration::sqlite::{MigrationRequest, SqliteMigrator};

use crate::prelude::*;

use super::CacheBucket;

/// What the cache knows of one image.
pub struct ImageEntry<'a> {
    pub key: &'a str,
    pub bucket: CacheBucket,
    pub size: u64,
    pub frame_count: Option<u32>,
    pub last_accessed: i64,
}

/// The index of the cached images. Only `ThumbnailCache` calls it, and it keeps the files in step with the rows.
///
/// A key is the text that is stored, because a damaged row can hold one that is not a `ThumbnailKey`.
#[derive(Clone)]
pub struct ThumbnailCacheRepo {
    db: SqlitePool,
}

impl ThumbnailCacheRepo {
    pub async fn open(file: &Path) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(file)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            // The cache is regenerable, so a power loss may lose the latest entries; the next open drops the rows whose files are gone.
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_secs(10));
        let db = SqlitePool::connect_with(options).await?;
        SqliteMigrator::migrate(&db, Self::migrations()).await?;
        Ok(Self { db })
    }

    /// The frame count of the entry. The outer `None` means that there is no entry.
    pub async fn frame_count(&self, key: &str) -> Result<Option<Option<u32>>> {
        let row: Option<(Option<i64>,)> = sqlx::query_as("SELECT frame_count FROM entries WHERE key = ?1").bind(key).fetch_optional(&self.db).await?;
        Ok(row.map(|(frame_count,)| frame_count.map(|count| count as u32)))
    }

    pub async fn contains(&self, key: &str) -> Result<bool> {
        let row: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM entries WHERE key = ?1").bind(key).fetch_optional(&self.db).await?;
        Ok(row.is_some())
    }

    pub async fn keys(&self) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar("SELECT key FROM entries").fetch_all(&self.db).await?)
    }

    pub async fn total_size(&self, bucket: CacheBucket) -> Result<u64> {
        let total: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(size), 0) FROM entries WHERE bucket = ?1")
            .bind(bucket.as_str())
            .fetch_one(&self.db)
            .await?;
        Ok(total as u64)
    }

    /// The key and the size of the entry of the bucket that was used longest ago.
    pub async fn oldest(&self, bucket: CacheBucket) -> Result<Option<(String, u64)>> {
        let row: Option<(String, i64)> = sqlx::query_as("SELECT key, size FROM entries WHERE bucket = ?1 ORDER BY last_accessed ASC LIMIT 1")
            .bind(bucket.as_str())
            .fetch_optional(&self.db)
            .await?;
        Ok(row.map(|(key, size)| (key, size as u64)))
    }

    /// The largest `last_accessed`, 0 when there is no entry.
    pub async fn latest_access(&self) -> Result<i64> {
        Ok(sqlx::query_scalar("SELECT COALESCE(MAX(last_accessed), 0) FROM entries").fetch_one(&self.db).await?)
    }

    /// Stores the entries in one transaction, each in place of one with the same key.
    pub async fn put_many(&self, entries: &[ImageEntry<'_>]) -> Result<()> {
        let mut transaction = self.db.begin().await?;
        for entry in entries {
            sqlx::query(
                "INSERT INTO entries (key, bucket, size, frame_count, last_accessed) VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(key) DO UPDATE SET bucket = ?2, size = ?3, frame_count = ?4, last_accessed = ?5",
            )
            .bind(entry.key)
            .bind(entry.bucket.as_str())
            .bind(entry.size as i64)
            .bind(entry.frame_count.map(i64::from))
            .bind(entry.last_accessed)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    /// Moves the last access of the keys forward in one transaction. A later one that is already stored stays.
    pub async fn touch_many<'a>(&self, touches: impl IntoIterator<Item = (&'a String, &'a i64)>) -> Result<()> {
        let mut transaction = self.db.begin().await?;
        for (key, last_accessed) in touches {
            sqlx::query("UPDATE entries SET last_accessed = MAX(last_accessed, ?2) WHERE key = ?1")
                .bind(key)
                .bind(last_accessed)
                .execute(&mut *transaction)
                .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn delete(&self, key: &str) -> Result<()> {
        sqlx::query("DELETE FROM entries WHERE key = ?1").bind(key).execute(&self.db).await?;
        Ok(())
    }

    fn migrations() -> Vec<MigrationRequest> {
        vec![MigrationRequest {
            name: "2026-10-01_thumbnail_cache_init".to_string(),
            queries: r#"
CREATE TABLE IF NOT EXISTS entries (
    key TEXT NOT NULL PRIMARY KEY,
    bucket TEXT NOT NULL CHECK (bucket IN ('thumbnail', 'display')),
    size INTEGER NOT NULL,
    frame_count INTEGER,
    last_accessed INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS index_entries_bucket_last_accessed ON entries(bucket, last_accessed);
"#
            .to_string(),
        }]
    }
}
