use std::collections::{HashMap, HashSet};

use sqlx::{Sqlite, SqlitePool, Transaction};

use omnius_core_migration::sqlite::{MigrationRequest, SqliteMigrator};

use crate::prelude::*;

#[derive(sqlx::FromRow)]
struct ShelfRecord {
    id: String,
    name: String,
    shelf_type: String,
    filter: String,
    display: String,
}

#[derive(sqlx::FromRow)]
struct LocationRecord {
    shelf_id: String,
    library_id: String,
    path: String,
}

#[derive(sqlx::FromRow)]
struct PatternRecord {
    shelf_id: String,
    pattern: String,
}

#[derive(sqlx::FromRow)]
struct FolderSettingRecord {
    library_id: String,
    path: String,
    display: String,
}

/// The tables of Shelves and folder settings. Only `ShelfService` calls it, after it has checked the input.
pub struct ShelfRepo {
    db: SqlitePool,
}

impl ShelfRepo {
    pub async fn open(db: SqlitePool) -> Result<Self> {
        SqliteMigrator::migrate(&db, Self::migrations()).await?;
        Ok(Self { db })
    }

    /// The migrations of the tables, in the order they are applied.
    ///
    /// The second records the default Shelf's id, and clears a record made before it, so that the next read creates the default Shelf again with its id.
    /// The third adds the Shelf type and the excluded places, and gives each existing Shelf its type by its Layouts: a Shelf whose Layout in either set is the
    /// timeline becomes a timeline Shelf and has that Layout unset, and every other Shelf is a normal one.
    /// The fourth renames the table of the locations of the Shelves, which were called starts, keeping its rows.
    /// The fifth replaces the excluded places with exclusion patterns, removes the descendants and archive choices of a Shelf, and removes a saved name condition.
    pub(super) fn migrations() -> Vec<MigrationRequest> {
        vec![
            MigrationRequest {
                name: "2026-11-26_shelves_and_folder_settings".to_string(),
                queries: r#"
CREATE TABLE shelves (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    name TEXT NOT NULL,
    position INTEGER NOT NULL,
    recursive INTEGER NOT NULL,
    inside_archives INTEGER NOT NULL,
    filter TEXT NOT NULL,
    display TEXT NOT NULL
);
CREATE INDEX shelves_user ON shelves (user_id, position);

CREATE TABLE shelf_starts (
    shelf_id TEXT NOT NULL REFERENCES shelves (id),
    position INTEGER NOT NULL,
    library_id TEXT NOT NULL,
    path TEXT NOT NULL,
    PRIMARY KEY (shelf_id, position)
);
CREATE INDEX shelf_starts_path ON shelf_starts (library_id, path);

CREATE TABLE folder_settings (
    user_id TEXT NOT NULL,
    library_id TEXT NOT NULL,
    path TEXT NOT NULL,
    display TEXT NOT NULL,
    PRIMARY KEY (user_id, library_id, path)
);

ALTER TABLE users ADD COLUMN default_shelf_created_at TEXT;
"#
                .to_string(),
            },
            MigrationRequest {
                name: "2026-11-29_default_shelf_id".to_string(),
                queries: r#"
ALTER TABLE users ADD COLUMN default_shelf_id TEXT;
UPDATE users SET default_shelf_created_at = NULL WHERE default_shelf_id IS NULL;
"#
                .to_string(),
            },
            MigrationRequest {
                name: "2026-11-30_shelf_type_and_excludes".to_string(),
                queries: r#"
ALTER TABLE shelves ADD COLUMN shelf_type TEXT NOT NULL DEFAULT 'normal';

CREATE TABLE shelf_excludes (
    shelf_id TEXT NOT NULL REFERENCES shelves (id),
    position INTEGER NOT NULL,
    library_id TEXT NOT NULL,
    path TEXT NOT NULL,
    PRIMARY KEY (shelf_id, position)
);
CREATE INDEX shelf_excludes_path ON shelf_excludes (library_id, path);

UPDATE shelves SET shelf_type = 'timeline'
    WHERE json_extract(display, '$.wide.view') = 'timeline' OR json_extract(display, '$.narrow.view') = 'timeline';
UPDATE shelves SET display = json_remove(display, '$.wide.view') WHERE json_extract(display, '$.wide.view') = 'timeline';
UPDATE shelves SET display = json_remove(display, '$.narrow.view') WHERE json_extract(display, '$.narrow.view') = 'timeline';
"#
                .to_string(),
            },
            MigrationRequest {
                name: "2026-11-30_shelf_locations".to_string(),
                queries: r#"
ALTER TABLE shelf_starts RENAME TO shelf_locations;
DROP INDEX shelf_starts_path;
CREATE INDEX shelf_locations_path ON shelf_locations (library_id, path);
"#
                .to_string(),
            },
            MigrationRequest {
                name: "2026-12-03_shelf_exclusion_patterns".to_string(),
                queries: r#"
DROP TABLE shelf_excludes;
ALTER TABLE shelves DROP COLUMN recursive;
ALTER TABLE shelves DROP COLUMN inside_archives;
CREATE TABLE shelf_exclude_patterns (
    shelf_id TEXT NOT NULL REFERENCES shelves (id),
    position INTEGER NOT NULL,
    pattern TEXT NOT NULL,
    PRIMARY KEY (shelf_id, position)
);
UPDATE shelves SET filter = json_remove(filter, '$.query');
"#
                .to_string(),
            },
        ]
    }

    pub async fn list(&self, user_id: &str) -> Result<Vec<Shelf>> {
        let mut transaction = self.db.begin().await?;
        let shelves = Self::read(&mut transaction, user_id).await?;
        transaction.commit().await?;
        Ok(shelves)
    }

    pub async fn default_shelf_id(&self, user_id: &str) -> Result<Option<String>> {
        Ok(
            sqlx::query_scalar::<_, String>("SELECT shelves.id FROM users JOIN shelves ON shelves.id = users.default_shelf_id AND shelves.user_id = users.id WHERE users.id = ?")
                .bind(user_id)
                .fetch_optional(&self.db)
                .await?,
        )
    }

    /// Puts a Shelf last under `id`, unless the user already has `max` Shelves.
    pub async fn create(&self, user_id: &str, id: String, input: ShelfInput, max: usize) -> Result<Shelf> {
        let mut transaction = self.db.begin_with("BEGIN IMMEDIATE").await?;
        if Self::count(&mut transaction, user_id).await? >= max {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message(format!("a user can have at most {max} shelves")));
        }
        let shelf = Self::insert(&mut transaction, user_id, id, input).await?;
        transaction.commit().await?;
        Ok(shelf)
    }

    pub async fn replace(&self, user_id: &str, shelf_id: &str, input: ShelfInput) -> Result<Shelf> {
        let mut transaction = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let updated = sqlx::query("UPDATE shelves SET name = ?, shelf_type = ?, filter = ?, display = ? WHERE id = ? AND user_id = ?")
            .bind(&input.name)
            .bind(input.shelf_type.as_str())
            .bind(Self::encode(&input.filter)?)
            .bind(Self::encode(&input.display)?)
            .bind(shelf_id)
            .bind(user_id)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
        if updated == 0 {
            return Err(Self::not_found());
        }
        sqlx::query("DELETE FROM shelf_locations WHERE shelf_id = ?")
            .bind(shelf_id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM shelf_exclude_patterns WHERE shelf_id = ?")
            .bind(shelf_id)
            .execute(&mut *transaction)
            .await?;
        Self::insert_places(&mut transaction, "shelf_locations", shelf_id, &input.scope.locations).await?;
        Self::insert_patterns(&mut transaction, shelf_id, &input.scope.exclude_patterns).await?;
        transaction.commit().await?;
        Ok(Shelf {
            id: shelf_id.to_string(),
            name: input.name,
            shelf_type: input.shelf_type,
            scope: input.scope,
            filter: input.filter,
            display: input.display,
        })
    }

    pub async fn delete(&self, user_id: &str, shelf_id: &str) -> Result<()> {
        let mut transaction = self.db.begin_with("BEGIN IMMEDIATE").await?;
        for table in ["shelf_locations", "shelf_exclude_patterns"] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM {table} WHERE shelf_id IN (SELECT id FROM shelves WHERE id = ? AND user_id = ?)"
            )))
            .bind(shelf_id)
            .bind(user_id)
            .execute(&mut *transaction)
            .await?;
        }
        let deleted = sqlx::query("DELETE FROM shelves WHERE id = ? AND user_id = ?")
            .bind(shelf_id)
            .bind(user_id)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
        if deleted == 0 {
            return Err(Self::not_found());
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn reorder(&self, user_id: &str, ids: &[String]) -> Result<Vec<Shelf>> {
        let mut transaction = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let held = sqlx::query_scalar::<_, String>("SELECT id FROM shelves WHERE user_id = ?")
            .bind(user_id)
            .fetch_all(&mut *transaction)
            .await?
            .into_iter()
            .collect::<HashSet<_>>();
        let named = ids.iter().cloned().collect::<HashSet<_>>();
        if ids.len() != held.len() || named != held {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message("the order must name every shelf exactly once"));
        }
        for (position, id) in ids.iter().enumerate() {
            sqlx::query("UPDATE shelves SET position = ? WHERE id = ?")
                .bind(position as i64)
                .bind(id)
                .execute(&mut *transaction)
                .await?;
        }
        let shelves = Self::read(&mut transaction, user_id).await?;
        transaction.commit().await?;
        Ok(shelves)
    }

    pub async fn folder_settings(&self, user_id: &str) -> Result<Vec<FolderSetting>> {
        let records: Vec<FolderSettingRecord> = sqlx::query_as("SELECT library_id, path, display FROM folder_settings WHERE user_id = ? ORDER BY library_id, path")
            .bind(user_id)
            .fetch_all(&self.db)
            .await?;
        records
            .into_iter()
            .map(|record| {
                Ok(FolderSetting {
                    display: Self::decode(&record.display)?,
                    library_id: record.library_id,
                    path: record.path,
                })
            })
            .collect()
    }

    pub async fn put_folder_setting(&self, user_id: &str, setting: &FolderSetting) -> Result<()> {
        sqlx::query(
            "INSERT INTO folder_settings (user_id, library_id, path, display) VALUES (?, ?, ?, ?) \
             ON CONFLICT(user_id, library_id, path) DO UPDATE SET display = excluded.display",
        )
        .bind(user_id)
        .bind(&setting.library_id)
        .bind(&setting.path)
        .bind(Self::encode(&setting.display)?)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub async fn delete_folder_setting(&self, user_id: &str, library_id: &str, path: &str) -> Result<()> {
        let deleted = sqlx::query("DELETE FROM folder_settings WHERE user_id = ? AND library_id = ? AND path = ?")
            .bind(user_id)
            .bind(library_id)
            .bind(path)
            .execute(&self.db)
            .await?
            .rows_affected();
        if deleted == 0 {
            return Err(Error::new(ErrorKind::NotFound).with_internal_message("the folder has no settings"));
        }
        Ok(())
    }

    pub async fn moved(&self, from_library: &str, from_path: &str, to_library: &str, to_path: &str) -> Result<()> {
        // Each statement takes the path itself and what is under it (starting with `path/`), not a sibling whose name only begins with it.
        let mut transaction = self.db.begin().await?;
        sqlx::query("DELETE FROM folder_settings WHERE library_id = ?1 AND (path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')")
            .bind(to_library)
            .bind(to_path)
            .execute(&mut *transaction)
            .await?;
        sqlx::query(
            "UPDATE folder_settings SET library_id = ?1, path = ?2 || substr(path, length(?4) + 1) \
             WHERE library_id = ?3 AND (path = ?4 OR substr(path, 1, length(?4) + 1) = ?4 || '/')",
        )
        .bind(to_library)
        .bind(to_path)
        .bind(from_library)
        .bind(from_path)
        .execute(&mut *transaction)
        .await?;
        for table in ["shelf_locations"] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE {table} SET library_id = ?1, path = ?2 || substr(path, length(?4) + 1) \
                 WHERE library_id = ?3 AND (path = ?4 OR substr(path, 1, length(?4) + 1) = ?4 || '/')"
            )))
            .bind(to_library)
            .bind(to_path)
            .bind(from_library)
            .bind(from_path)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn moved_folder(&self, from_library: &str, from_path: &str, to_library: &str, to_path: &str) -> Result<()> {
        let mut transaction = self.db.begin().await?;
        sqlx::query("UPDATE OR IGNORE folder_settings SET library_id = ?, path = ? WHERE library_id = ? AND path = ?")
            .bind(to_library)
            .bind(to_path)
            .bind(from_library)
            .bind(from_path)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM folder_settings WHERE library_id = ? AND path = ?")
            .bind(from_library)
            .bind(from_path)
            .execute(&mut *transaction)
            .await?;
        for table in ["shelf_locations"] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE {table} SET library_id = ?, path = ? WHERE library_id = ? AND path = ?"
            )))
            .bind(to_library)
            .bind(to_path)
            .bind(from_library)
            .bind(from_path)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn forget(&self, library_id: &str, path: &str) -> Result<()> {
        sqlx::query("DELETE FROM folder_settings WHERE library_id = ?1 AND (?2 = '/' OR path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')")
            .bind(library_id)
            .bind(path)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn needs_default_shelf(&self, user_id: &str) -> Result<bool> {
        Ok(
            sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM users WHERE id = ? AND default_shelf_created_at IS NULL)")
                .bind(user_id)
                .fetch_one(&self.db)
                .await?,
        )
    }

    /// Creates the default Shelf `id` over `locations` and records it on the user, unless the record is set already or the user has `max` Shelves.
    pub async fn create_default(&self, user_id: &str, id: String, now: &str, locations: &[ShelfLocation], max: usize) -> Result<()> {
        // The update comes first, so that of two first reads, the later one finds the record set.
        let mut transaction = self.db.begin().await?;
        let recorded = sqlx::query("UPDATE users SET default_shelf_created_at = ? WHERE id = ? AND default_shelf_created_at IS NULL")
            .bind(now)
            .bind(user_id)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
        // A user who already has the most Shelves gets the default one at a later read, once there is room.
        if recorded == 0 || Self::count(&mut transaction, user_id).await? >= max {
            transaction.rollback().await?;
            return Ok(());
        }
        let shelf = Self::insert(&mut transaction, user_id, id, ShelfInput::default_shelf(locations)).await?;
        sqlx::query("UPDATE users SET default_shelf_id = ? WHERE id = ?")
            .bind(&shelf.id)
            .bind(user_id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(())
    }

    async fn insert(transaction: &mut Transaction<'_, Sqlite>, user_id: &str, id: String, input: ShelfInput) -> Result<Shelf> {
        sqlx::query(
            "INSERT INTO shelves (id, user_id, name, shelf_type, position, filter, display) \
             SELECT ?1, ?2, ?3, ?6, COALESCE(MAX(position) + 1, 0), ?4, ?5 FROM shelves WHERE user_id = ?2",
        )
        .bind(&id)
        .bind(user_id)
        .bind(&input.name)
        .bind(Self::encode(&input.filter)?)
        .bind(Self::encode(&input.display)?)
        .bind(input.shelf_type.as_str())
        .execute(&mut **transaction)
        .await?;
        Self::insert_places(transaction, "shelf_locations", &id, &input.scope.locations).await?;
        Self::insert_patterns(transaction, &id, &input.scope.exclude_patterns).await?;
        Ok(Shelf {
            id,
            name: input.name,
            shelf_type: input.shelf_type,
            scope: input.scope,
            filter: input.filter,
            display: input.display,
        })
    }

    /// Writes the locations of one Shelf into `shelf_locations` in the order given.
    async fn insert_places(transaction: &mut Transaction<'_, Sqlite>, table: &str, shelf_id: &str, places: &[ShelfLocation]) -> Result<()> {
        let sql = format!("INSERT INTO {table} (shelf_id, position, library_id, path) VALUES (?, ?, ?, ?)");
        for (position, place) in places.iter().enumerate() {
            sqlx::query(sqlx::AssertSqlSafe(sql.clone()))
                .bind(shelf_id)
                .bind(position as i64)
                .bind(&place.library_id)
                .bind(&place.path)
                .execute(&mut **transaction)
                .await?;
        }
        Ok(())
    }

    /// Writes the exclusion patterns of one Shelf into `shelf_exclude_patterns` in the order given.
    async fn insert_patterns(transaction: &mut Transaction<'_, Sqlite>, shelf_id: &str, patterns: &[String]) -> Result<()> {
        for (position, pattern) in patterns.iter().enumerate() {
            sqlx::query("INSERT INTO shelf_exclude_patterns (shelf_id, position, pattern) VALUES (?, ?, ?)")
                .bind(shelf_id)
                .bind(position as i64)
                .bind(pattern)
                .execute(&mut **transaction)
                .await?;
        }
        Ok(())
    }

    async fn count(transaction: &mut Transaction<'_, Sqlite>, user_id: &str) -> Result<usize> {
        let count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM shelves WHERE user_id = ?")
            .bind(user_id)
            .fetch_one(&mut **transaction)
            .await?;
        Ok(usize::try_from(count)?)
    }

    async fn read(transaction: &mut Transaction<'_, Sqlite>, user_id: &str) -> Result<Vec<Shelf>> {
        let records: Vec<ShelfRecord> = sqlx::query_as("SELECT id, name, shelf_type, filter, display FROM shelves WHERE user_id = ? ORDER BY position")
            .bind(user_id)
            .fetch_all(&mut **transaction)
            .await?;
        let mut locations = Self::read_places(transaction, "shelf_locations", user_id).await?;
        let mut patterns = Self::read_patterns(transaction, user_id).await?;
        records
            .into_iter()
            .map(|record| {
                Ok(Shelf {
                    shelf_type: ShelfType::parse(&record.shelf_type)?,
                    scope: ShelfScope {
                        locations: locations.remove(&record.id).unwrap_or_default(),
                        exclude_patterns: patterns.remove(&record.id).unwrap_or_default(),
                    },
                    filter: Self::decode(&record.filter)?,
                    display: Self::decode(&record.display)?,
                    id: record.id,
                    name: record.name,
                })
            })
            .collect()
    }

    /// The exclusion patterns of every Shelf of the user, by Shelf id, each in its order.
    async fn read_patterns(transaction: &mut Transaction<'_, Sqlite>, user_id: &str) -> Result<HashMap<String, Vec<String>>> {
        let records: Vec<PatternRecord> = sqlx::query_as(
            "SELECT shelf_exclude_patterns.shelf_id, shelf_exclude_patterns.pattern FROM shelf_exclude_patterns \
             JOIN shelves ON shelves.id = shelf_exclude_patterns.shelf_id WHERE shelves.user_id = ? \
             ORDER BY shelf_exclude_patterns.shelf_id, shelf_exclude_patterns.position",
        )
        .bind(user_id)
        .fetch_all(&mut **transaction)
        .await?;
        let mut by_shelf = HashMap::<String, Vec<String>>::new();
        for record in records {
            by_shelf.entry(record.shelf_id).or_default().push(record.pattern);
        }
        Ok(by_shelf)
    }

    /// The places of every Shelf of the user held in `table`, by Shelf id, each in its order.
    async fn read_places(transaction: &mut Transaction<'_, Sqlite>, table: &str, user_id: &str) -> Result<HashMap<String, Vec<ShelfLocation>>> {
        let sql = format!(
            "SELECT {table}.shelf_id, {table}.library_id, {table}.path FROM {table} \
             JOIN shelves ON shelves.id = {table}.shelf_id WHERE shelves.user_id = ? ORDER BY {table}.shelf_id, {table}.position"
        );
        let records: Vec<LocationRecord> = sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(user_id).fetch_all(&mut **transaction).await?;
        let mut by_shelf = HashMap::<String, Vec<ShelfLocation>>::new();
        for record in records {
            by_shelf.entry(record.shelf_id).or_default().push(ShelfLocation {
                library_id: record.library_id,
                path: record.path,
            });
        }
        Ok(by_shelf)
    }

    fn encode<T: serde::Serialize>(value: &T) -> Result<String> {
        serde_json::to_string(value).map_err(|error| Error::from_error(error, ErrorKind::SerdeError))
    }

    fn decode<T: serde::de::DeserializeOwned>(value: &str) -> Result<T> {
        serde_json::from_str(value).map_err(|error| Error::from_error(error, ErrorKind::SerdeError).with_internal_message("a stored value is unreadable"))
    }

    fn not_found() -> Error {
        Error::new(ErrorKind::NotFound).with_internal_message("shelf not found")
    }

    // omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
    #[cfg(test)]
    pub fn pool(&self) -> &SqlitePool {
        &self.db
    }
}
