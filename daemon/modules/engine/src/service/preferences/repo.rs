use sqlx::SqlitePool;

use omnius_core_migration::sqlite::{MigrationRequest, SqliteMigrator};

use crate::prelude::*;

/// The row of display preferences. Only `PreferencesService` calls it, after it has checked the value.
pub(crate) struct PreferencesRepo {
    db: SqlitePool,
}

impl PreferencesRepo {
    pub async fn open(db: SqlitePool) -> Result<Self> {
        let requests = vec![MigrationRequest {
            name: "2026-10-05_preferences".to_string(),
            queries: r#"
CREATE TABLE preferences (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    value TEXT NOT NULL
);
"#
            .to_string(),
        }];
        SqliteMigrator::migrate(&db, requests).await?;
        Ok(Self { db })
    }

    pub async fn read(&self) -> Result<Option<String>> {
        Ok(sqlx::query_scalar::<_, String>("SELECT value FROM preferences WHERE id = 1")
            .fetch_optional(&self.db)
            .await?)
    }

    pub async fn write(&self, value: &str) -> Result<()> {
        sqlx::query("INSERT INTO preferences (id, value) VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET value = excluded.value")
            .bind(value)
            .execute(&self.db)
            .await?;
        Ok(())
    }
}
