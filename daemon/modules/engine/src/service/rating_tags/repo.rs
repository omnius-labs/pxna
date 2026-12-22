use std::collections::HashSet;

use jiff::Timestamp;
use sqlx::SqlitePool;

use omnius_core_migration::sqlite::{MigrationRequest, SqliteMigrator};

use crate::{model::Rating, prelude::*};

/// Reads and writes the tables of ratings and tags. Only `RatingTagService` calls it, after it has checked the input and ordered the write.
pub struct RatingTagRepo {
    db: SqlitePool,
}

impl RatingTagRepo {
    pub async fn open(db: SqlitePool) -> Result<Self> {
        let requests = vec![MigrationRequest {
            name: "2026-10-17_rating_tags".to_string(),
            queries: r#"
CREATE TABLE entry_ratings (
    user_id TEXT NOT NULL,
    library_id TEXT NOT NULL,
    path TEXT NOT NULL,
    rating TEXT NOT NULL CHECK (rating IN ('good', 'bad')),
    updated_at TEXT NOT NULL,
    PRIMARY KEY (user_id, library_id, path)
);

CREATE TABLE tags (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id TEXT NOT NULL,
    name TEXT NOT NULL,
    UNIQUE (user_id, name)
);

CREATE TABLE entry_tags (
    user_id TEXT NOT NULL,
    library_id TEXT NOT NULL,
    path TEXT NOT NULL,
    tag_id INTEGER NOT NULL REFERENCES tags (id),
    PRIMARY KEY (user_id, library_id, path, tag_id)
);

CREATE INDEX entry_tags_tag ON entry_tags (tag_id);
"#
            .to_string(),
        }];
        SqliteMigrator::migrate(&db, requests).await?;
        Ok(Self { db })
    }

    pub async fn rating(&self, user_id: &str, library_id: &str, path: &str) -> Result<Option<Rating>> {
        let value = sqlx::query_scalar::<_, String>("SELECT rating FROM entry_ratings WHERE user_id = ? AND library_id = ? AND path = ?")
            .bind(user_id)
            .bind(library_id)
            .bind(path)
            .fetch_optional(&self.db)
            .await?;
        value.as_deref().map(Rating::parse).transpose()
    }

    pub async fn set_rating(&self, user_id: &str, library_id: &str, path: &str, rating: Option<Rating>) -> Result<()> {
        match rating {
            Some(rating) => {
                sqlx::query(
                    "INSERT INTO entry_ratings (user_id, library_id, path, rating, updated_at) VALUES (?, ?, ?, ?, ?) \
                     ON CONFLICT(user_id, library_id, path) DO UPDATE SET rating = excluded.rating, updated_at = excluded.updated_at",
                )
                .bind(user_id)
                .bind(library_id)
                .bind(path)
                .bind(rating.as_str())
                .bind(Timestamp::now().to_string())
                .execute(&self.db)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM entry_ratings WHERE user_id = ? AND library_id = ? AND path = ?")
                    .bind(user_id)
                    .bind(library_id)
                    .bind(path)
                    .execute(&self.db)
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn entry_tags(&self, user_id: &str, library_id: &str, path: &str) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar::<_, String>(
            "SELECT tags.name FROM entry_tags JOIN tags ON tags.id = entry_tags.tag_id \
             WHERE entry_tags.user_id = ? AND entry_tags.library_id = ? AND entry_tags.path = ? ORDER BY tags.name",
        )
        .bind(user_id)
        .bind(library_id)
        .bind(path)
        .fetch_all(&self.db)
        .await?)
    }

    /// Replaces the tags of an Entry with `names` in one transaction, creating the words that are new.
    pub async fn replace_entry_tags(&self, user_id: &str, library_id: &str, path: &str, names: &[&str]) -> Result<()> {
        let mut transaction = self.db.begin().await?;
        sqlx::query("DELETE FROM entry_tags WHERE user_id = ? AND library_id = ? AND path = ?")
            .bind(user_id)
            .bind(library_id)
            .bind(path)
            .execute(&mut *transaction)
            .await?;
        for name in names {
            sqlx::query("INSERT OR IGNORE INTO tags (user_id, name) VALUES (?, ?)")
                .bind(user_id)
                .bind(name)
                .execute(&mut *transaction)
                .await?;
            sqlx::query(
                "INSERT INTO entry_tags (user_id, library_id, path, tag_id) \
                 SELECT ?, ?, ?, id FROM tags WHERE user_id = ? AND name = ?",
            )
            .bind(user_id)
            .bind(library_id)
            .bind(path)
            .bind(user_id)
            .bind(name)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn rated_paths(&self, user_id: &str, library_id: &str, rating: Rating) -> Result<HashSet<String>> {
        Ok(
            sqlx::query_scalar::<_, String>("SELECT path FROM entry_ratings WHERE user_id = ? AND library_id = ? AND rating = ?")
                .bind(user_id)
                .bind(library_id)
                .bind(rating.as_str())
                .fetch_all(&self.db)
                .await?
                .into_iter()
                .collect(),
        )
    }

    pub async fn all_rated_paths(&self, user_id: &str, library_id: &str) -> Result<HashSet<String>> {
        Ok(sqlx::query_scalar::<_, String>("SELECT path FROM entry_ratings WHERE user_id = ? AND library_id = ?")
            .bind(user_id)
            .bind(library_id)
            .fetch_all(&self.db)
            .await?
            .into_iter()
            .collect())
    }

    pub async fn tagged_paths(&self, user_id: &str, library_id: &str, name: &str) -> Result<HashSet<String>> {
        Ok(sqlx::query_scalar::<_, String>(
            "SELECT entry_tags.path FROM entry_tags JOIN tags ON tags.id = entry_tags.tag_id \
             WHERE entry_tags.user_id = ? AND entry_tags.library_id = ? AND tags.name = ?",
        )
        .bind(user_id)
        .bind(library_id)
        .bind(name)
        .fetch_all(&self.db)
        .await?
        .into_iter()
        .collect())
    }

    /// Moves the rows of `from_path` and everything under it below `to_path`, after it has removed the rows that were at the destination.
    pub async fn move_rows(&self, from_library: &str, from_path: &str, to_library: &str, to_path: &str) -> Result<()> {
        // 各文は、`path` が指定の path そのものか、その下（`path/` で始まる）の行を指す。名前が前方一致するだけの Entry は含めない。
        let mut transaction = self.db.begin().await?;
        sqlx::query("DELETE FROM entry_ratings WHERE library_id = ?1 AND (path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')")
            .bind(to_library)
            .bind(to_path)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM entry_tags WHERE library_id = ?1 AND (path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')")
            .bind(to_library)
            .bind(to_path)
            .execute(&mut *transaction)
            .await?;
        sqlx::query(
            "UPDATE entry_ratings SET library_id = ?1, path = ?2 || substr(path, length(?4) + 1) \
             WHERE library_id = ?3 AND (path = ?4 OR substr(path, 1, length(?4) + 1) = ?4 || '/')",
        )
        .bind(to_library)
        .bind(to_path)
        .bind(from_library)
        .bind(from_path)
        .execute(&mut *transaction)
        .await?;
        sqlx::query(
            "UPDATE entry_tags SET library_id = ?1, path = ?2 || substr(path, length(?4) + 1) \
             WHERE library_id = ?3 AND (path = ?4 OR substr(path, 1, length(?4) + 1) = ?4 || '/')",
        )
        .bind(to_library)
        .bind(to_path)
        .bind(from_library)
        .bind(from_path)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    /// Deletes the rows of `path` and everything under it. `/` deletes every row of the Library. The vocabulary stays.
    pub async fn delete_rows(&self, library_id: &str, path: &str) -> Result<()> {
        let mut transaction = self.db.begin().await?;
        sqlx::query("DELETE FROM entry_ratings WHERE library_id = ?1 AND (?2 = '/' OR path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')")
            .bind(library_id)
            .bind(path)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM entry_tags WHERE library_id = ?1 AND (?2 = '/' OR path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')")
            .bind(library_id)
            .bind(path)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn tags(&self, user_id: &str) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar::<_, String>("SELECT name FROM tags WHERE user_id = ? ORDER BY name")
            .bind(user_id)
            .fetch_all(&self.db)
            .await?)
    }

    // omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
    #[cfg(test)]
    pub fn pool(&self) -> &SqlitePool {
        &self.db
    }
}
