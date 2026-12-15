use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use sqlx::{Sqlite, SqlitePool, Transaction};

use omnius_core_base::{clock::Clock, tsid::TsidProvider};
use omnius_core_migration::sqlite::{MigrationRequest, SqliteMigrator};

use crate::prelude::*;

/// Reads and writes each user's Shelves and folder settings, and keeps their paths in step with moves and deletes. It migrates its tables itself.
///
/// The migration alters `users`, so `AuthService` must be created on the same database first.
/// The Scope, the Filter, and the paths of the locations are checked by the caller, which gives the paths in normal form.
pub struct ShelfService {
    db: SqlitePool,
    clock: Arc<dyn Clock + Send + Sync>,
    tsid_provider: Arc<Mutex<dyn TsidProvider + Send + Sync>>,
}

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

impl ShelfService {
    /// How many Shelves a user has at most.
    pub const MAX_SHELVES: usize = 200;

    pub async fn new(db: SqlitePool, clock: Arc<dyn Clock + Send + Sync>, tsid_provider: Arc<Mutex<dyn TsidProvider + Send + Sync>>) -> Result<Self> {
        SqliteMigrator::migrate(&db, Self::migrations()).await?;
        Ok(Self { db, clock, tsid_provider })
    }

    /// The migrations of the tables, in the order they are applied.
    ///
    /// The second records the default Shelf's id, and clears a record made before it, so that the next read creates the default Shelf again with its id.
    /// The third adds the Shelf type and the excluded places, and gives each existing Shelf its type by its Layouts: a Shelf whose Layout in either set is the
    /// timeline becomes a timeline Shelf and has that Layout unset, and every other Shelf is a normal one.
    /// The fourth renames the table of the locations of the Shelves, which were called starts, keeping its rows.
    /// The fifth replaces the excluded places with exclusion patterns, removes the descendants and archive choices of a Shelf, and removes a saved name condition.
    fn migrations() -> Vec<MigrationRequest> {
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

    /// The user's Shelves in their order.
    pub async fn list(&self, user_id: &str) -> Result<Vec<Shelf>> {
        let mut transaction = self.db.begin().await?;
        let shelves = Self::read(&mut transaction, user_id).await?;
        transaction.commit().await?;
        Ok(shelves)
    }

    /// The id of the user's default Shelf while a Shelf with it exists.
    pub async fn default_shelf_id(&self, user_id: &str) -> Result<Option<String>> {
        Ok(
            sqlx::query_scalar::<_, String>("SELECT shelves.id FROM users JOIN shelves ON shelves.id = users.default_shelf_id AND shelves.user_id = users.id WHERE users.id = ?")
                .bind(user_id)
                .fetch_optional(&self.db)
                .await?,
        )
    }

    /// Creates a Shelf and puts it last.
    pub async fn create(&self, user_id: &str, input: &ShelfInput) -> Result<Shelf> {
        let input = input.normalized()?;
        let mut transaction = self.db.begin_with("BEGIN IMMEDIATE").await?;
        if Self::count(&mut transaction, user_id).await? >= Self::MAX_SHELVES {
            return Err(Error::new(ErrorKind::InvalidInput).with_message(format!("a user can have at most {} shelves", Self::MAX_SHELVES)));
        }
        let shelf = self.insert(&mut transaction, user_id, input).await?;
        transaction.commit().await?;
        Ok(shelf)
    }

    /// Replaces a Shelf whole, keeping its id and position.
    pub async fn replace(&self, user_id: &str, shelf_id: &str, input: &ShelfInput) -> Result<Shelf> {
        let input = input.normalized()?;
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

    /// Orders the user's Shelves as `ids` names them, which must be every one of them once, and returns them.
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
            return Err(Error::new(ErrorKind::InvalidInput).with_message("the order must name every shelf exactly once"));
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

    /// The user's folder settings, in the order of the Library ids and the paths.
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

    /// Saves one folder's display values, replacing what it had. The timeline Layout is `InvalidInput`.
    pub async fn put_folder_setting(&self, user_id: &str, setting: &FolderSetting) -> Result<()> {
        setting.display.validate_for_grid_or_list()?;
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
            return Err(Error::new(ErrorKind::NotFound).with_message("the folder has no settings"));
        }
        Ok(())
    }

    /// Carries what is at or under `from` to `to` after it has been renamed or moved there: the folder settings and the Shelf locations of every user.
    ///
    /// The folder settings at or under `to` belonged to what the move replaced, so they are removed first. A location that named it keeps naming `to`.
    /// An exclusion pattern is not a path, so a move does not change it.
    pub async fn moved(&self, from_library: &str, from_path: &str, to_library: &str, to_path: &str) -> Result<()> {
        if from_library == to_library && from_path == to_path {
            return Ok(());
        }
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

    /// Carries the settings of the folder `from` itself, and the Shelf locations naming it, to `to`, after its Entries have been moved there one by one.
    ///
    /// What is under it is carried as each Entry moves. Where `to` already has settings, they are kept and those of `from` are dropped.
    pub async fn moved_folder(&self, from_library: &str, from_path: &str, to_library: &str, to_path: &str) -> Result<()> {
        if from_library == to_library && from_path == to_path {
            return Ok(());
        }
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

    /// Removes the folder settings of every user at or under `path`. The Shelf locations and exclusion patterns are kept: a location names nothing until something is there again, and a pattern matches nothing.
    /// `/` removes every folder setting of the Library, for a change that removed its root.
    pub async fn forget(&self, library_id: &str, path: &str) -> Result<()> {
        sqlx::query("DELETE FROM folder_settings WHERE library_id = ?1 AND (?2 = '/' OR path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')")
            .bind(library_id)
            .bind(path)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Whether the user's default Shelf has not been recorded as created yet.
    pub async fn needs_default_shelf(&self, user_id: &str) -> Result<bool> {
        Ok(
            sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM users WHERE id = ? AND default_shelf_created_at IS NULL)")
                .bind(user_id)
                .fetch_one(&self.db)
                .await?,
        )
    }

    /// Creates the user's default Shelf over `locations` and records it on the user, on the first call that gives a location for them.
    ///
    /// Later calls do nothing. With no location, nothing is created or recorded.
    pub async fn create_default(&self, user_id: &str, locations: &[ShelfLocation]) -> Result<()> {
        if locations.is_empty() || !self.needs_default_shelf(user_id).await? {
            return Ok(());
        }

        // The update comes first, so that of two first reads, the later one finds the record set.
        let mut transaction = self.db.begin().await?;
        let recorded = sqlx::query("UPDATE users SET default_shelf_created_at = ? WHERE id = ? AND default_shelf_created_at IS NULL")
            .bind(self.clock.now().to_string())
            .bind(user_id)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
        // A user who already has the most Shelves gets the default one at a later read, once there is room.
        if recorded == 0 || Self::count(&mut transaction, user_id).await? >= Self::MAX_SHELVES {
            transaction.rollback().await?;
            return Ok(());
        }
        let shelf = self.insert(&mut transaction, user_id, ShelfInput::default_shelf(locations)).await?;
        sqlx::query("UPDATE users SET default_shelf_id = ? WHERE id = ?")
            .bind(&shelf.id)
            .bind(user_id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(())
    }

    async fn insert(&self, transaction: &mut Transaction<'_, Sqlite>, user_id: &str, input: ShelfInput) -> Result<Shelf> {
        let id = format!("shf_{}", self.tsid_provider.lock().create());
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
        serde_json::from_str(value).map_err(|error| Error::from_error(error, ErrorKind::SerdeError).with_message("a stored value is unreadable"))
    }

    fn not_found() -> Error {
        Error::new(ErrorKind::NotFound).with_message("shelf not found")
    }
}

#[cfg(test)]
mod tests {
    use omnius_core_base::{clock::ClockUtc, tsid::TsidProviderImpl};
    use rand::{SeedableRng as _, rngs::ChaCha20Rng};
    use testresult::TestResult;

    use super::*;
    use crate::service::AuthService;

    struct Fixture {
        _dir: tempfile::TempDir,
        service: ShelfService,
        /// The registered owner, whose row in `users` records the default Shelf.
        owner: String,
    }

    async fn fixture() -> TestResult<Fixture> {
        let dir = tempfile::tempdir()?;
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(dir.path().join("sqlite.db"))
            .create_if_missing(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
            .busy_timeout(std::time::Duration::from_secs(10));
        let db = SqlitePool::connect_with(options).await?;
        let clock = Arc::new(ClockUtc);
        let tsid_provider = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16)));
        let auth = AuthService::new(db.clone(), clock.clone(), tsid_provider.clone()).await?;
        let owner = auth.create_owner("owner", "password1", SessionTransport::Bearer).await?.user.id;
        let service = ShelfService::new(db, clock, tsid_provider).await?;
        Ok(Fixture { _dir: dir, service, owner })
    }

    fn location(library_id: &str, path: &str) -> ShelfLocation {
        ShelfLocation {
            library_id: library_id.to_string(),
            path: path.to_string(),
        }
    }

    fn input(name: &str, locations: &[ShelfLocation]) -> ShelfInput {
        ShelfInput {
            name: name.to_string(),
            shelf_type: ShelfType::Normal,
            scope: ShelfScope {
                locations: locations.to_vec(),
                exclude_patterns: Vec::new(),
            },
            filter: ShelfFilter::default(),
            display: DisplayValues::default(),
        }
    }

    fn names(shelves: &[Shelf]) -> Vec<&str> {
        shelves.iter().map(|shelf| shelf.name.as_str()).collect()
    }

    #[tokio::test]
    async fn the_default_shelf_is_created_once_from_the_given_locations_test() -> TestResult {
        let Fixture { _dir, service, owner } = fixture().await?;
        let locations = [location("photos", "/"), location("videos", "/")];

        service.create_default(&owner, &locations).await?;
        let shelves = service.list(&owner).await?;
        assert_eq!(names(&shelves), ["Timeline"]);
        let default = &shelves[0];
        assert!(default.id.starts_with("shf_"));
        assert_eq!(default.shelf_type, ShelfType::Timeline);
        assert_eq!(
            default.scope,
            ShelfScope {
                locations: locations.to_vec(),
                exclude_patterns: ShelfScope::DEFAULT_EXCLUDE_PATTERNS.iter().map(|pattern| pattern.to_string()).collect(),
            }
        );
        assert_eq!(default.filter.kinds, Some(vec!["image".to_string(), "video".to_string()]));
        assert_eq!(default.display, DisplayValues::default(), "the timeline Layout is the type's, not a display value");

        service.create_default(&owner, &[location("other", "/")]).await?;
        assert_eq!(service.list(&owner).await?, shelves, "a later call changes nothing");
        service.delete(&owner, &default.id).await?;
        service.create_default(&owner, &locations).await?;
        assert!(service.list(&owner).await?.is_empty(), "a deleted default Shelf is not created again");
        Ok(())
    }

    #[tokio::test]
    async fn the_default_shelf_is_named_by_its_id_while_it_exists_test() -> TestResult {
        let Fixture { _dir, service, owner } = fixture().await?;
        assert_eq!(service.default_shelf_id(&owner).await?, None, "nothing is named before the first read");
        service.create_default(&owner, &[location("photos", "/")]).await?;
        let shelves = service.list(&owner).await?;
        let default = shelves[0].id.clone();
        assert_eq!(service.default_shelf_id(&owner).await?.as_deref(), Some(default.as_str()));

        let other = service.create(&owner, &input("Other", &[location("photos", "/a")])).await?;
        service.replace(&owner, &default, &input("Renamed", &[location("photos", "/b")])).await?;
        service.reorder(&owner, &[other.id.clone(), default.clone()]).await?;
        assert_eq!(
            service.default_shelf_id(&owner).await?.as_deref(),
            Some(default.as_str()),
            "renaming and reordering keep it"
        );

        service.delete(&owner, &default).await?;
        assert_eq!(service.default_shelf_id(&owner).await?, None, "a deleted default Shelf is named by nothing");
        service.create_default(&owner, &[location("photos", "/")]).await?;
        assert_eq!(names(&service.list(&owner).await?), ["Other"], "and is not created again");
        Ok(())
    }

    #[tokio::test]
    async fn a_record_made_before_the_id_is_cleared_and_the_default_shelf_is_created_again_test() -> TestResult {
        let dir = tempfile::tempdir()?;
        let options = sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("sqlite.db")).create_if_missing(true);
        let db = SqlitePool::connect_with(options).await?;
        let clock = Arc::new(ClockUtc);
        let tsid_provider = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16)));
        let auth = AuthService::new(db.clone(), clock.clone(), tsid_provider.clone()).await?;
        let owner = auth.create_owner("owner", "password1", SessionTransport::Bearer).await?.user.id;
        // The state as it was before the id was recorded: the first migration only, and a record without an id.
        SqliteMigrator::migrate(&db, ShelfService::migrations().into_iter().take(1).collect()).await?;
        sqlx::query("UPDATE users SET default_shelf_created_at = '2026-11-27T00:00:00Z' WHERE id = ?")
            .bind(&owner)
            .execute(&db)
            .await?;

        let service = ShelfService::new(db, clock, tsid_provider).await?;
        service.create_default(&owner, &[location("photos", "/")]).await?;
        let shelves = service.list(&owner).await?;
        assert_eq!(names(&shelves), ["Timeline"]);
        assert_eq!(service.default_shelf_id(&owner).await?.as_deref(), Some(shelves[0].id.as_str()));
        Ok(())
    }

    #[tokio::test]
    async fn the_locations_saved_before_the_table_was_renamed_are_kept_test() -> TestResult {
        let dir = tempfile::tempdir()?;
        let options = sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("sqlite.db")).create_if_missing(true);
        let db = SqlitePool::connect_with(options).await?;
        let clock = Arc::new(ClockUtc);
        let tsid_provider = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16)));
        let auth = AuthService::new(db.clone(), clock.clone(), tsid_provider.clone()).await?;
        let owner = auth.create_owner("owner", "password1", SessionTransport::Bearer).await?.user.id;
        // The state as it was before the rename: a Shelf whose locations are in `shelf_starts`.
        SqliteMigrator::migrate(&db, ShelfService::migrations().into_iter().take(2).collect()).await?;
        sqlx::query("INSERT INTO shelves (id, user_id, name, position, recursive, inside_archives, filter, display) VALUES ('s1', ?, 'Old', 0, 1, 0, '{}', '{}')")
            .bind(&owner)
            .execute(&db)
            .await?;
        sqlx::query("INSERT INTO shelf_starts (shelf_id, position, library_id, path) VALUES ('s1', 0, 'photos', '/b'), ('s1', 1, 'videos', '/a')")
            .execute(&db)
            .await?;

        let service = ShelfService::new(db, clock, tsid_provider).await?;
        assert_eq!(
            locations_of(&service, &owner).await?,
            [("photos".to_string(), "/b".to_string()), ("videos".to_string(), "/a".to_string())]
        );
        // The index follows the table, so a move still finds the locations by their path.
        service.moved("photos", "/b", "photos", "/c").await?;
        assert_eq!(locations_of(&service, &owner).await?[0], ("photos".to_string(), "/c".to_string()));
        let indexes: Vec<String> = sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'shelf_locations' AND sql IS NOT NULL")
            .fetch_all(&service.db)
            .await?;
        assert_eq!(indexes, ["shelf_locations_path"]);
        Ok(())
    }

    #[tokio::test]
    async fn a_read_with_no_location_leaves_the_default_shelf_to_a_later_read_test() -> TestResult {
        let Fixture { _dir, service, owner } = fixture().await?;
        assert!(service.list(&owner).await?.is_empty());
        service.create_default(&owner, &[]).await?;
        assert!(service.list(&owner).await?.is_empty());
        service.create_default(&owner, &[location("photos", "/")]).await?;
        assert_eq!(names(&service.list(&owner).await?), ["Timeline"]);
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn two_first_reads_at_once_create_one_default_shelf_test() -> TestResult {
        for _ in 0..10 {
            let Fixture { _dir, service, owner } = fixture().await?;
            let service = Arc::new(service);
            let calls = (0..4)
                .map(|_| {
                    let (service, owner) = (service.clone(), owner.clone());
                    tokio::spawn(async move { service.create_default(&owner, &[location("photos", "/")]).await })
                })
                .collect::<Vec<_>>();
            for call in calls {
                call.await??;
            }
            assert_eq!(names(&service.list(&owner).await?), ["Timeline"]);
        }
        Ok(())
    }

    #[tokio::test]
    async fn shelves_are_created_last_replaced_whole_and_deleted_test() -> TestResult {
        let Fixture { _dir, service, .. } = fixture().await?;
        let mut first = input("  First  ", &[location("photos", "/a"), location("photos", "/a"), location("gone", "/missing")]);
        first.shelf_type = ShelfType::Timeline;
        first.scope.exclude_patterns = vec!["**/a/old/**".to_string(), "x".to_string()];
        first.filter = ShelfFilter {
            rating: Some("good".to_string()),
            tags: Some(vec!["trip".to_string()]),
            kinds: Some(vec!["folder".to_string()]),
        };
        first.display = DisplayValues {
            narrow: Some(DisplayValueSet {
                view: Some(DisplayLayout::List),
                tile_size: Some(5),
                thumbnail_shape: Some(ThumbnailShape::Fit),
            }),
            sort: Some(SortPreference {
                key: SortKey::Size,
                order: SortOrder::Desc,
            }),
            archive_open: Some(ArchiveOpen::Viewer),
            ..DisplayValues::default()
        };

        let created = service.create("u1", &first).await?;
        assert_eq!(created.name, "First", "the name is trimmed");
        assert_eq!((&created.scope, &created.filter, &created.display), (&first.scope, &first.filter, &first.display));
        assert_eq!(created.shelf_type, ShelfType::Timeline);
        let second = service.create("u1", &input("Second", &[location("photos", "/")])).await?;
        assert_eq!(service.list("u1").await?, vec![created.clone(), second.clone()]);

        let replaced = service.replace("u1", &created.id, &input("Renamed", &[location("videos", "/b")])).await?;
        assert_eq!(replaced.id, created.id);
        assert_eq!(replaced.filter, ShelfFilter::default(), "a replacement keeps nothing of the old value");
        assert_eq!(
            (replaced.shelf_type, replaced.scope.exclude_patterns.len()),
            (ShelfType::Normal, 0),
            "the type and the exclusion patterns are replaced too"
        );
        assert_eq!(service.list("u1").await?, vec![replaced, second.clone()], "the position is kept");

        service.delete("u1", &created.id).await?;
        assert_eq!(service.list("u1").await?, vec![second]);
        let locations: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM shelf_locations").fetch_one(&service.db).await?;
        assert_eq!(locations, 1, "a deleted Shelf's locations are gone");
        let patterns: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM shelf_exclude_patterns").fetch_one(&service.db).await?;
        assert_eq!(patterns, 0, "a deleted Shelf's exclusion patterns are gone");
        let third = service.create("u1", &input("Third", &[location("photos", "/")])).await?;
        assert_eq!(service.list("u1").await?.last(), Some(&third));
        Ok(())
    }

    #[tokio::test]
    async fn the_order_must_name_every_shelf_once_test() -> TestResult {
        let Fixture { _dir, service, .. } = fixture().await?;
        let mut ids = Vec::new();
        for name in ["a", "b", "c"] {
            ids.push(service.create("u1", &input(name, &[location("photos", "/")])).await?.id);
        }
        let other = service.create("u2", &input("other", &[location("photos", "/")])).await?.id;

        let reordered = service.reorder("u1", &[ids[2].clone(), ids[0].clone(), ids[1].clone()]).await?;
        assert_eq!(names(&reordered), ["c", "a", "b"]);
        assert_eq!(service.list("u1").await?, reordered);
        service.create("u1", &input("d", &[location("photos", "/")])).await?;
        assert_eq!(names(&service.list("u1").await?), ["c", "a", "b", "d"]);

        let missing = vec![ids[0].clone(), ids[1].clone(), ids[2].clone()];
        let twice = vec![ids[0].clone(), ids[0].clone(), ids[1].clone(), ids[2].clone()];
        let unknown = vec![ids[0].clone(), ids[1].clone(), ids[2].clone(), "shf_unknown".to_string()];
        let foreign = vec![ids[0].clone(), ids[1].clone(), ids[2].clone(), other];
        for order in [missing, twice, unknown, foreign, Vec::new()] {
            let error = service.reorder("u1", &order).await.unwrap_err();
            assert_eq!(*error.kind(), ErrorKind::InvalidInput, "{order:?}");
        }
        assert_eq!(names(&service.list("u1").await?), ["c", "a", "b", "d"], "a refused order changes nothing");
        assert!(service.reorder("u3", &[]).await?.is_empty(), "a user with no Shelf names none");
        Ok(())
    }

    #[tokio::test]
    async fn the_name_and_the_tile_size_are_limited_test() -> TestResult {
        let Fixture { _dir, service, .. } = fixture().await?;
        let locations = [location("photos", "/")];
        let longest = "あ".repeat(ShelfInput::MAX_NAME_LENGTH);
        let saved = service.create("u1", &input(&format!(" {longest} "), &locations)).await?;
        assert_eq!(saved.name, longest, "the length counts characters after trimming");

        let mut oversized = input("tile", &locations);
        oversized.display.wide = Some(DisplayValueSet {
            tile_size: Some(6),
            ..DisplayValueSet::default()
        });
        let mut undersized = oversized.clone();
        undersized.display = DisplayValues {
            narrow: Some(DisplayValueSet {
                tile_size: Some(0),
                ..DisplayValueSet::default()
            }),
            ..DisplayValues::default()
        };
        let long = "x".repeat(ShelfInput::MAX_NAME_LENGTH + 1);
        for invalid in [input("", &locations), input(" \t ", &locations), input(&long, &locations), oversized, undersized] {
            assert_eq!(*service.create("u1", &invalid).await.unwrap_err().kind(), ErrorKind::InvalidInput, "{invalid:?}");
            assert_eq!(
                *service.replace("u1", &saved.id, &invalid).await.unwrap_err().kind(),
                ErrorKind::InvalidInput,
                "{invalid:?}"
            );
        }
        assert_eq!(service.list("u1").await?, vec![saved]);
        Ok(())
    }

    #[tokio::test]
    async fn a_user_has_at_most_the_limit_of_shelves_test() -> TestResult {
        let Fixture { _dir, service, owner } = fixture().await?;
        let value = input("shelf", &[location("photos", "/")]);
        for _ in 0..ShelfService::MAX_SHELVES {
            service.create(&owner, &value).await?;
        }
        assert_eq!(*service.create(&owner, &value).await.unwrap_err().kind(), ErrorKind::InvalidInput);
        service.create("u2", &value).await?;

        service.create_default(&owner, &[location("photos", "/")]).await?;
        let shelves = service.list(&owner).await?;
        assert_eq!(shelves.len(), ShelfService::MAX_SHELVES, "the default Shelf does not exceed the limit");
        service.delete(&owner, &shelves[0].id).await?;
        service.create_default(&owner, &[location("photos", "/")]).await?;
        let shelves = service.list(&owner).await?;
        assert_eq!(shelves.last().map(|shelf| shelf.name.as_str()), Some("Timeline"), "it is created once there is room");
        Ok(())
    }

    fn setting(library_id: &str, path: &str, tile_size: u8) -> FolderSetting {
        FolderSetting {
            library_id: library_id.to_string(),
            path: path.to_string(),
            display: DisplayValues {
                wide: Some(DisplayValueSet {
                    tile_size: Some(tile_size),
                    ..DisplayValueSet::default()
                }),
                ..DisplayValues::default()
            },
        }
    }

    async fn settings(service: &ShelfService, user_id: &str) -> TestResult<Vec<(String, String, u8)>> {
        Ok(service
            .folder_settings(user_id)
            .await?
            .into_iter()
            .map(|setting| (setting.library_id, setting.path, setting.display.wide.and_then(|set| set.tile_size).unwrap_or_default()))
            .collect())
    }

    fn rows(values: &[(&str, &str, u8)]) -> Vec<(String, String, u8)> {
        values
            .iter()
            .map(|(library_id, path, tile_size)| (library_id.to_string(), path.to_string(), *tile_size))
            .collect()
    }

    async fn locations_of(service: &ShelfService, user_id: &str) -> TestResult<Vec<(String, String)>> {
        let shelves = service.list(user_id).await?;
        Ok(shelves
            .into_iter()
            .flat_map(|shelf| shelf.scope.locations)
            .map(|location| (location.library_id, location.path))
            .collect())
    }

    fn places(values: &[(&str, &str)]) -> Vec<(String, String)> {
        values.iter().map(|(library_id, path)| (library_id.to_string(), path.to_string())).collect()
    }

    #[tokio::test]
    async fn folder_settings_are_put_replaced_and_removed_test() -> TestResult {
        let Fixture { _dir, service, .. } = fixture().await?;
        assert!(service.folder_settings("u1").await?.is_empty());
        service.put_folder_setting("u1", &setting("photos", "/b", 2)).await?;
        service.put_folder_setting("u1", &setting("photos", "/a", 1)).await?;
        service.put_folder_setting("u2", &setting("photos", "/a", 5)).await?;
        let replaced = FolderSetting {
            display: DisplayValues {
                archive_open: Some(ArchiveOpen::Viewer),
                ..DisplayValues::default()
            },
            ..setting("photos", "/a", 1)
        };
        service.put_folder_setting("u1", &replaced).await?;
        assert_eq!(service.folder_settings("u1").await?, vec![replaced, setting("photos", "/b", 2)]);

        for (narrow, tile_size, view) in [
            (false, None, Some(DisplayLayout::Timeline)),
            (true, None, Some(DisplayLayout::Timeline)),
            (false, Some(6), None),
        ] {
            let mut invalid = setting("photos", "/b", 3);
            let set = Some(DisplayValueSet {
                view,
                tile_size,
                thumbnail_shape: None,
            });
            if narrow {
                invalid.display.narrow = set;
            } else {
                invalid.display.wide = set;
            }
            let error = service.put_folder_setting("u1", &invalid).await.unwrap_err();
            assert_eq!(*error.kind(), ErrorKind::InvalidInput, "{invalid:?}");
        }

        service.delete_folder_setting("u1", "photos", "/a").await?;
        assert_eq!(settings(&service, "u1").await?, rows(&[("photos", "/b", 2)]), "a refused value changes nothing");
        assert_eq!(*service.delete_folder_setting("u1", "photos", "/a").await.unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(*service.delete_folder_setting("u1", "photos", "/").await.unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(settings(&service, "u2").await?, rows(&[("photos", "/a", 5)]));
        Ok(())
    }

    #[tokio::test]
    async fn a_move_carries_what_is_at_and_under_the_path_test() -> TestResult {
        let Fixture { _dir, service, .. } = fixture().await?;
        for (path, tile_size) in [("/a", 1), ("/a/sub", 2), ("/a-sibling", 3)] {
            service.put_folder_setting("u1", &setting("photos", path, tile_size)).await?;
        }
        service.put_folder_setting("u2", &setting("photos", "/a", 4)).await?;
        let locations = [location("photos", "/a"), location("photos", "/a/sub/deep"), location("photos", "/a-sibling")];
        service.create("u1", &input("s", &locations)).await?;

        service.moved("photos", "/a", "videos", "/moved").await?;
        assert_eq!(
            settings(&service, "u1").await?,
            rows(&[("photos", "/a-sibling", 3), ("videos", "/moved", 1), ("videos", "/moved/sub", 2)])
        );
        assert_eq!(settings(&service, "u2").await?, rows(&[("videos", "/moved", 4)]), "every user's rows move");
        assert_eq!(
            locations_of(&service, "u1").await?,
            places(&[("videos", "/moved"), ("videos", "/moved/sub/deep"), ("photos", "/a-sibling")])
        );
        service.moved("videos", "/moved", "videos", "/moved").await?;
        assert_eq!(settings(&service, "u2").await?, rows(&[("videos", "/moved", 4)]));
        Ok(())
    }

    #[tokio::test]
    async fn a_replacing_move_drops_the_destinations_settings_and_keeps_its_locations_test() -> TestResult {
        let Fixture { _dir, service, .. } = fixture().await?;
        service.put_folder_setting("u1", &setting("photos", "/new", 1)).await?;
        for (path, tile_size) in [("/old", 2), ("/old/only", 3)] {
            service.put_folder_setting("u1", &setting("photos", path, tile_size)).await?;
        }
        service.create("u1", &input("s", &[location("photos", "/old"), location("photos", "/new")])).await?;

        service.moved("photos", "/new", "photos", "/old").await?;
        assert_eq!(settings(&service, "u1").await?, rows(&[("photos", "/old", 1)]));
        assert_eq!(
            locations_of(&service, "u1").await?,
            places(&[("photos", "/old"), ("photos", "/old")]),
            "a location given twice is kept"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_folder_moved_entry_by_entry_carries_only_itself_and_keeps_the_destinations_settings_test() -> TestResult {
        let Fixture { _dir, service, .. } = fixture().await?;
        for (path, tile_size) in [("/src", 1), ("/src/sub", 2), ("/dst", 3)] {
            service.put_folder_setting("u1", &setting("photos", path, tile_size)).await?;
        }
        service.put_folder_setting("u2", &setting("photos", "/src", 4)).await?;
        service.create("u1", &input("s", &[location("photos", "/src"), location("photos", "/src/sub")])).await?;

        service.moved_folder("photos", "/src", "photos", "/dst").await?;
        assert_eq!(settings(&service, "u1").await?, rows(&[("photos", "/dst", 3), ("photos", "/src/sub", 2)]));
        assert_eq!(
            settings(&service, "u2").await?,
            rows(&[("photos", "/dst", 4)]),
            "a user without settings there gets the moved ones"
        );
        assert_eq!(locations_of(&service, "u1").await?, places(&[("photos", "/dst"), ("photos", "/src/sub")]));

        service.moved_folder("photos", "/dst", "photos", "/dst").await?;
        assert_eq!(settings(&service, "u2").await?, rows(&[("photos", "/dst", 4)]));
        Ok(())
    }

    #[tokio::test]
    async fn forgetting_a_path_removes_settings_and_keeps_locations_test() -> TestResult {
        let Fixture { _dir, service, .. } = fixture().await?;
        for (path, tile_size) in [("/a", 1), ("/a/sub", 2), ("/ab", 3)] {
            service.put_folder_setting("u1", &setting("photos", path, tile_size)).await?;
        }
        service.put_folder_setting("u1", &setting("videos", "/a", 4)).await?;
        service.create("u1", &input("s", &[location("photos", "/a"), location("photos", "/a/sub")])).await?;

        service.forget("photos", "/a").await?;
        assert_eq!(settings(&service, "u1").await?, rows(&[("photos", "/ab", 3), ("videos", "/a", 4)]));
        assert_eq!(locations_of(&service, "u1").await?, places(&[("photos", "/a"), ("photos", "/a/sub")]));
        Ok(())
    }

    #[tokio::test]
    async fn another_users_shelf_is_not_found_test() -> TestResult {
        let Fixture { _dir, service, .. } = fixture().await?;
        let value = input("mine", &[location("photos", "/")]);
        let mine = service.create("u1", &value).await?;
        assert!(service.list("u2").await?.is_empty());
        for (user, id) in [("u2", mine.id.as_str()), ("u1", "shf_unknown")] {
            assert_eq!(
                *service.replace(user, id, &input("theirs", &[location("videos", "/")])).await.unwrap_err().kind(),
                ErrorKind::NotFound
            );
            assert_eq!(*service.delete(user, id).await.unwrap_err().kind(), ErrorKind::NotFound);
        }
        assert_eq!(service.list("u1").await?, vec![mine]);
        Ok(())
    }

    async fn patterns_of(service: &ShelfService, user_id: &str) -> TestResult<Vec<String>> {
        let shelves = service.list(user_id).await?;
        Ok(shelves.into_iter().flat_map(|shelf| shelf.scope.exclude_patterns).collect())
    }

    #[tokio::test]
    async fn a_shelf_keeps_its_type_and_excluded_places_in_order_test() -> TestResult {
        let Fixture { _dir, service, .. } = fixture().await?;
        let mut value = input("t", &[location("photos", "/")]);
        value.shelf_type = ShelfType::Timeline;
        value.scope.exclude_patterns = vec!["**/b/**".to_string(), "**/a/**".to_string(), "**/b/**".to_string()];
        let created = service.create("u1", &value).await?;
        assert_eq!(created.shelf_type, ShelfType::Timeline);
        let listed = service.list("u1").await?;
        assert_eq!(listed[0].shelf_type, ShelfType::Timeline);
        assert_eq!(
            listed[0].scope.exclude_patterns, value.scope.exclude_patterns,
            "a pattern given twice is kept, in the order given"
        );
        assert!(service.list("u2").await?.is_empty());

        value.scope.exclude_patterns = Vec::new();
        value.shelf_type = ShelfType::Normal;
        service.replace("u1", &created.id, &value).await?;
        let listed = service.list("u1").await?;
        assert_eq!((listed[0].shelf_type, listed[0].scope.exclude_patterns.len()), (ShelfType::Normal, 0));
        Ok(())
    }

    #[tokio::test]
    async fn the_timeline_layout_cannot_be_saved_in_a_shelf_test() -> TestResult {
        let Fixture { _dir, service, .. } = fixture().await?;
        for narrow in [false, true] {
            let mut value = input("t", &[location("photos", "/")]);
            let set = Some(DisplayValueSet {
                view: Some(DisplayLayout::Timeline),
                ..DisplayValueSet::default()
            });
            if narrow {
                value.display.narrow = set;
            } else {
                value.display.wide = set;
            }
            assert_eq!(*service.create("u1", &value).await.unwrap_err().kind(), ErrorKind::InvalidInput);
        }
        assert!(service.list("u1").await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn a_move_carries_the_locations_and_leaves_the_patterns_test() -> TestResult {
        let Fixture { _dir, service, .. } = fixture().await?;
        let mut value = input("s", &[location("photos", "/")]);
        value.scope.exclude_patterns = vec!["**/cache/**".to_string(), "**/._*".to_string()];
        service.create("u1", &value).await?;

        service.moved("photos", "/a", "videos", "/moved").await?;
        assert_eq!(locations_of(&service, "u1").await?[0], ("photos".to_string(), "/".to_string()));
        service.moved_folder("photos", "/", "photos", "/other").await?;
        assert_eq!(locations_of(&service, "u1").await?[0], ("photos".to_string(), "/other".to_string()));
        assert_eq!(patterns_of(&service, "u1").await?, value.scope.exclude_patterns, "a move does not change a pattern");
        service.forget("photos", "/other").await?;
        assert_eq!(patterns_of(&service, "u1").await?, value.scope.exclude_patterns, "a delete keeps the patterns");
        Ok(())
    }

    #[tokio::test]
    async fn a_shelf_saved_before_exclusion_patterns_loses_its_places_and_name_condition_test() -> TestResult {
        let dir = tempfile::tempdir()?;
        let options = sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("sqlite.db")).create_if_missing(true);
        let db = SqlitePool::connect_with(options).await?;
        let clock = Arc::new(ClockUtc);
        let tsid_provider = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16)));
        let auth = AuthService::new(db.clone(), clock.clone(), tsid_provider.clone()).await?;
        let owner = auth.create_owner("owner", "password1", SessionTransport::Bearer).await?.user.id;
        // The state before exclusion patterns existed: the first four migrations only.
        SqliteMigrator::migrate(&db, ShelfService::migrations().into_iter().take(4).collect()).await?;
        sqlx::query("INSERT INTO shelves (id, user_id, name, position, recursive, inside_archives, filter, display) VALUES ('shf_old', ?, 'Old', 0, 1, 1, ?, '{}')")
            .bind(&owner)
            .bind(r#"{"query":"sea","rating":"good","tags":["trip"],"kinds":["image"]}"#)
            .execute(&db)
            .await?;
        sqlx::query("INSERT INTO shelf_excludes (shelf_id, position, library_id, path) VALUES ('shf_old', 0, 'photos', '/old')")
            .execute(&db)
            .await?;

        let service = ShelfService::new(db, clock, tsid_provider).await?;
        let shelves = service.list(&owner).await?;
        assert_eq!(shelves.len(), 1);
        assert!(shelves[0].scope.exclude_patterns.is_empty(), "the earlier excluded place is dropped");
        assert_eq!(shelves[0].filter.rating.as_deref(), Some("good"), "the other conditions are kept");
        assert_eq!(shelves[0].filter.tags.as_deref(), Some(&["trip".to_string()][..]));
        let filter: String = sqlx::query_scalar("SELECT filter FROM shelves WHERE id = 'shf_old'").fetch_one(&service.db).await?;
        assert!(!filter.contains("query"), "the name condition is removed from the stored filter: {filter}");
        Ok(())
    }

    #[tokio::test]
    async fn a_shelf_saved_before_the_type_takes_it_from_its_layouts_test() -> TestResult {
        let dir = tempfile::tempdir()?;
        let options = sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("sqlite.db")).create_if_missing(true);
        let db = SqlitePool::connect_with(options).await?;
        let clock = Arc::new(ClockUtc);
        let tsid_provider = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(0), 16)));
        let auth = AuthService::new(db.clone(), clock.clone(), tsid_provider.clone()).await?;
        let owner = auth.create_owner("owner", "password1", SessionTransport::Bearer).await?.user.id;
        // The state before the Shelf type existed: the first two migrations only.
        SqliteMigrator::migrate(&db, ShelfService::migrations().into_iter().take(2).collect()).await?;
        let legacy = [
            ("shf_wide", r#"{"wide":{"view":"timeline","tileSize":4},"sort":{"key":"name","order":"asc"}}"#),
            ("shf_narrow", r#"{"narrow":{"view":"timeline"}}"#),
            ("shf_both", r#"{"wide":{"view":"timeline"},"narrow":{"view":"timeline","thumbnailShape":"fit"}}"#),
            ("shf_list", r#"{"wide":{"view":"list"},"narrow":{"view":"grid"}}"#),
            ("shf_none", "{}"),
        ];
        for (position, (id, display)) in legacy.iter().enumerate() {
            sqlx::query("INSERT INTO shelves (id, user_id, name, position, recursive, inside_archives, filter, display) VALUES (?, ?, ?, ?, 1, 0, '{}', ?)")
                .bind(id)
                .bind(&owner)
                .bind(id)
                .bind(position as i64)
                .bind(display)
                .execute(&db)
                .await?;
        }

        let service = ShelfService::new(db, clock, tsid_provider).await?;
        let shelves = service.list(&owner).await?;
        let found = shelves
            .iter()
            .map(|shelf| {
                (
                    shelf.id.as_str(),
                    shelf.shelf_type,
                    shelf.display.wide.and_then(|set| set.view),
                    shelf.display.narrow.and_then(|set| set.view),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            found,
            vec![
                ("shf_wide", ShelfType::Timeline, None, None),
                ("shf_narrow", ShelfType::Timeline, None, None),
                ("shf_both", ShelfType::Timeline, None, None),
                ("shf_list", ShelfType::Normal, Some(DisplayLayout::List), Some(DisplayLayout::Grid)),
                ("shf_none", ShelfType::Normal, None, None),
            ]
        );
        assert_eq!(shelves[0].display.wide.and_then(|set| set.tile_size), Some(4), "the other display values are kept");
        assert_eq!(shelves[2].display.narrow.and_then(|set| set.thumbnail_shape), Some(ThumbnailShape::Fit));
        assert!(shelves.iter().all(|shelf| shelf.scope.exclude_patterns.is_empty()));
        Ok(())
    }
}
