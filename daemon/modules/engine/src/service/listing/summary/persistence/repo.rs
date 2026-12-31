use std::path::{Path, PathBuf};

use sqlx::{
    Sqlite, SqlitePool, Transaction,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};

use crate::{prelude::*, service::listing::ListingInvalidation};

const FORMAT_VERSION: i64 = 1;
/// The primary SQLite result codes of a file that is damaged (`SQLITE_CORRUPT`) or is not a database (`SQLITE_NOTADB`).
const DAMAGED_CODES: [i32; 2] = [11, 26];

/// How much the table may hold.
#[derive(Debug, Clone, Copy)]
pub struct SummaryLimits {
    pub entries: i64,
    pub payload_bytes: i64,
}

pub struct SummaryRow<'a> {
    pub cache_key: &'a str,
    pub library: &'a str,
    pub path: &'a str,
    pub payload: &'a [u8],
    pub checksum: &'a str,
    /// How much the row counts against `SummaryLimits::entries`.
    pub entry_count: i64,
    pub used_at: i64,
}

#[derive(sqlx::FromRow)]
pub struct StoredPayload {
    pub payload: Vec<u8>,
    pub checksum: String,
}

/// The stored summaries, in a file of their own. Only `SummaryPersistence` calls it.
pub struct SummaryRepo {
    pub(super) db: SqlitePool,
    file: PathBuf,
}

impl SummaryRepo {
    /// Opens the file, creating it when there is none. A file that is damaged or of another format is replaced by an empty one.
    pub async fn open(file: PathBuf) -> Result<Self> {
        if let Some(dir) = file.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        let db = match Self::connect(&file).await {
            Err(error) if *error.kind() == ErrorKind::InvalidFormat => {
                warn!(?error, "discarding invalid derived summary index");
                Self::remove_files(&file).await?;
                Self::connect(&file).await?
            }
            connected => connected?,
        };
        Ok(Self { db, file })
    }

    /// Closes the file and deletes it, so that the next run does not read its rows.
    pub async fn discard(&self) -> Result<()> {
        self.db.close().await;
        Self::remove_files(&self.file).await
    }

    /// Finds the summary of the key. One that is over the limits is not read.
    pub async fn find(&self, cache_key: &str, limits: SummaryLimits) -> Result<Option<StoredPayload>> {
        let stored = sqlx::query_as("SELECT payload, checksum FROM summaries WHERE cache_key = ? AND length(payload) <= ? AND entry_count <= ?")
            .bind(cache_key)
            .bind(limits.payload_bytes)
            .bind(limits.entries)
            .fetch_optional(&self.db)
            .await?;
        Ok(stored)
    }

    /// Stores the summary in place of one with the same key, and deletes others until the table fits the limits, in one transaction.
    pub async fn put(&self, row: SummaryRow<'_>, limits: SummaryLimits) -> Result<()> {
        let mut transaction = self.db.begin().await?;
        sqlx::query(
            "INSERT OR REPLACE INTO summaries (cache_key, library, path, payload, checksum, entry_count, used_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(row.cache_key)
        .bind(row.library)
        .bind(row.path)
        .bind(row.payload)
        .bind(row.checksum)
        .bind(row.entry_count)
        .bind(row.used_at)
        .execute(&mut *transaction)
        .await?;
        Self::trim_in(&mut transaction, limits).await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn set_used_at(&self, cache_key: &str, used_at: i64) -> Result<()> {
        sqlx::query("UPDATE summaries SET used_at = ? WHERE cache_key = ?")
            .bind(used_at)
            .bind(cache_key)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn delete(&self, cache_key: &str) -> Result<()> {
        sqlx::query("DELETE FROM summaries WHERE cache_key = ?").bind(cache_key).execute(&self.db).await?;
        Ok(())
    }

    /// Deletes every summary that the change affects, in one transaction.
    pub async fn delete_affected(&self, invalidation: &ListingInvalidation) -> Result<()> {
        let mut transaction = self.db.begin().await?;
        for library in invalidation.entries().keys() {
            let rows: Vec<(String, String)> = sqlx::query_as("SELECT cache_key, path FROM summaries WHERE library = ?")
                .bind(library)
                .fetch_all(&mut *transaction)
                .await?;
            for (cache_key, _) in rows.iter().filter(|(_, path)| invalidation.affects(library, path)) {
                sqlx::query("DELETE FROM summaries WHERE cache_key = ?").bind(cache_key).execute(&mut *transaction).await?;
            }
        }
        transaction.commit().await?;
        Ok(())
    }

    /// Deletes the summaries used longest ago until the table fits the limits.
    pub async fn trim(&self, limits: SummaryLimits) -> Result<()> {
        let mut transaction = self.db.begin().await?;
        Self::trim_in(&mut transaction, limits).await?;
        transaction.commit().await?;
        Ok(())
    }

    async fn trim_in(transaction: &mut Transaction<'_, Sqlite>, limits: SummaryLimits) -> Result<()> {
        loop {
            let (entries, payload_bytes): (i64, i64) = sqlx::query_as("SELECT COALESCE(SUM(entry_count), 0), COALESCE(SUM(length(payload)), 0) FROM summaries")
                .fetch_one(&mut **transaction)
                .await?;
            if entries <= limits.entries && payload_bytes <= limits.payload_bytes {
                return Ok(());
            }
            sqlx::query("DELETE FROM summaries WHERE cache_key = (SELECT cache_key FROM summaries ORDER BY used_at, cache_key LIMIT 1)")
                .execute(&mut **transaction)
                .await?;
        }
    }

    async fn connect(file: &Path) -> Result<SqlitePool> {
        let options = SqliteConnectOptions::new().filename(file).create_if_missing(true);
        let db = SqlitePoolOptions::new().max_connections(2).connect_with(options).await.map_err(Self::sql_error)?;
        if let Err(error) = Self::initialize(&db).await {
            db.close().await;
            return Err(error);
        }
        Ok(db)
    }

    /// Creates the table, and checks that the file can be read and written.
    async fn initialize(db: &SqlitePool) -> Result<()> {
        // Not a connect option: a connection that fails while connecting is dropped without waiting for its file to close,
        // and Windows cannot delete the file until then. A failure here goes through `db.close()`, which waits.
        sqlx::query("PRAGMA journal_mode = WAL").execute(db).await.map_err(Self::sql_error)?;

        let check: String = sqlx::query_scalar("PRAGMA quick_check").fetch_one(db).await.map_err(Self::sql_error)?;
        if check != "ok" {
            return Err(Error::new(ErrorKind::InvalidFormat).with_message("summary index integrity check failed"));
        }
        let version: i64 = sqlx::query_scalar("PRAGMA user_version").fetch_one(db).await.map_err(Self::sql_error)?;
        if !matches!(version, 0 | FORMAT_VERSION) {
            return Err(Error::new(ErrorKind::InvalidFormat).with_message("unknown summary index format"));
        }

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS summaries (\
             cache_key TEXT PRIMARY KEY, \
             library TEXT NOT NULL, \
             path TEXT NOT NULL, \
             payload BLOB NOT NULL, \
             checksum TEXT NOT NULL, \
             entry_count INTEGER NOT NULL, \
             used_at INTEGER NOT NULL)",
        )
        .execute(db)
        .await
        .map_err(Self::sql_error)?;
        sqlx::query("SELECT cache_key, library, path, payload, checksum, entry_count, used_at FROM summaries LIMIT 0")
            .fetch_all(db)
            .await
            .map_err(|error| Error::from_error(error, ErrorKind::InvalidFormat).with_message("unexpected summary index columns"))?;

        // A file that can only be read must not be used: its rows would stay after the folders change.
        let mut transaction = db.begin().await.map_err(Self::sql_error)?;
        sqlx::query("INSERT OR REPLACE INTO summaries VALUES ('write-check', '', '', x'', '', 0, 0)")
            .execute(&mut *transaction)
            .await
            .map_err(Self::sql_error)?;
        sqlx::query("DELETE FROM summaries WHERE cache_key = 'write-check'")
            .execute(&mut *transaction)
            .await
            .map_err(Self::sql_error)?;
        // The number is `FORMAT_VERSION`: a PRAGMA takes no bound value.
        sqlx::query("PRAGMA user_version = 1").execute(&mut *transaction).await.map_err(Self::sql_error)?;
        transaction.commit().await.map_err(Self::sql_error)?;
        Ok(())
    }

    /// Reports a damaged file as `InvalidFormat`, which `open` answers by replacing the file.
    fn sql_error(error: sqlx::Error) -> Error {
        let code = match &error {
            sqlx::Error::Database(error) => error.code().and_then(|code| code.parse::<i32>().ok()),
            _ => None,
        };
        let damaged = code.is_some_and(|code| DAMAGED_CODES.contains(&(code & 0xff)));
        Error::from_error(error, if damaged { ErrorKind::InvalidFormat } else { ErrorKind::DatabaseError })
    }

    async fn remove_files(file: &Path) -> Result<()> {
        for suffix in ["", "-wal", "-shm"] {
            let path = PathBuf::from(format!("{}{suffix}", file.display()));
            match tokio::fs::remove_file(path).await {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
                _ => {}
            }
        }
        Ok(())
    }
}
