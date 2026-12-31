use omnius_core_migration::sqlite::MigrationRequest;

/// The tables of the timeline index and the triggers that keep its counts.
pub struct TimelineSchema;

impl TimelineSchema {
    /// Keep the per-month counts in step with the rows of `timeline_entries` in the same transaction that adds, removes, or changes them.
    ///
    /// A count is held per Library, month, kind, and whether the Entry is inside an archive, that is, whether its path differs from its
    /// local file's. A count is raised by an upsert, since a conflict clause of a statement that fires a trigger overrides `INSERT OR IGNORE` in its
    /// body, and the upsert of a row is such a statement. The migrator splits statements on `;`, so triggers, whose bodies hold several statements,
    /// are created outside the migrations. They are created with `IF NOT EXISTS` after the migrations, and the migration that changed the key dropped the old ones.
    pub const TRIGGERS: &[&str] = &[
        r#"
CREATE TRIGGER IF NOT EXISTS timeline_entries_insert AFTER INSERT ON timeline_entries BEGIN
    INSERT INTO timeline_months (library_id, month, kind, inside_archive, count)
    VALUES (NEW.library_id, substr(NEW.date, 1, 7), NEW.kind, NEW.path <> NEW.file_path, 1)
    ON CONFLICT (library_id, month, kind, inside_archive) DO UPDATE SET count = count + 1;
END
"#,
        r#"
CREATE TRIGGER IF NOT EXISTS timeline_entries_delete AFTER DELETE ON timeline_entries BEGIN
    UPDATE timeline_months SET count = count - 1
    WHERE library_id = OLD.library_id AND month = substr(OLD.date, 1, 7) AND kind = OLD.kind AND inside_archive = (OLD.path <> OLD.file_path);
    DELETE FROM timeline_months
    WHERE library_id = OLD.library_id AND month = substr(OLD.date, 1, 7) AND kind = OLD.kind AND inside_archive = (OLD.path <> OLD.file_path) AND count <= 0;
END
"#,
        r#"
CREATE TRIGGER IF NOT EXISTS timeline_entries_update AFTER UPDATE OF library_id, path, file_path, kind, date ON timeline_entries
WHEN OLD.library_id <> NEW.library_id OR substr(OLD.date, 1, 7) <> substr(NEW.date, 1, 7) OR OLD.kind <> NEW.kind
    OR (OLD.path <> OLD.file_path) <> (NEW.path <> NEW.file_path) BEGIN
    UPDATE timeline_months SET count = count - 1
    WHERE library_id = OLD.library_id AND month = substr(OLD.date, 1, 7) AND kind = OLD.kind AND inside_archive = (OLD.path <> OLD.file_path);
    DELETE FROM timeline_months
    WHERE library_id = OLD.library_id AND month = substr(OLD.date, 1, 7) AND kind = OLD.kind AND inside_archive = (OLD.path <> OLD.file_path) AND count <= 0;
    INSERT INTO timeline_months (library_id, month, kind, inside_archive, count)
    VALUES (NEW.library_id, substr(NEW.date, 1, 7), NEW.kind, NEW.path <> NEW.file_path, 1)
    ON CONFLICT (library_id, month, kind, inside_archive) DO UPDATE SET count = count + 1;
END
"#,
    ];

    /// The migrations of the tables, in the order they are applied.
    pub fn migrations() -> Vec<MigrationRequest> {
        vec![
            MigrationRequest {
                name: "2026-10-14_timeline_index".to_string(),
                queries: r#"
CREATE TABLE timeline_files (
    library_id TEXT NOT NULL,
    path TEXT NOT NULL,
    size INTEGER,
    modified_ns INTEGER,
    archive_identity TEXT,
    generation INTEGER NOT NULL,
    PRIMARY KEY (library_id, path)
) WITHOUT ROWID;
CREATE TABLE timeline_entries (
    library_id TEXT NOT NULL,
    path TEXT NOT NULL,
    file_path TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('image', 'video')),
    date TEXT NOT NULL,
    date_source TEXT NOT NULL,
    date_instant INTEGER,
    size INTEGER NOT NULL,
    modified_ns INTEGER,
    readonly INTEGER NOT NULL,
    PRIMARY KEY (library_id, path)
) WITHOUT ROWID;
CREATE INDEX timeline_entries_order ON timeline_entries (library_id, date DESC, path);
CREATE INDEX timeline_entries_file ON timeline_entries (library_id, file_path);
CREATE TABLE timeline_months (
    library_id TEXT NOT NULL,
    month TEXT NOT NULL,
    count INTEGER NOT NULL,
    PRIMARY KEY (library_id, month)
) WITHOUT ROWID;
CREATE TABLE timeline_scans (
    library_id TEXT NOT NULL PRIMARY KEY,
    generation INTEGER NOT NULL,
    completed_at INTEGER
) WITHOUT ROWID;
CREATE TABLE timeline_settings (
    key TEXT NOT NULL PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;
"#
                .to_string(),
            },
            MigrationRequest {
                // The rows are read in timeline-date order across Libraries, so the index of the order begins with the date.
                name: "2026-10-24_timeline_cross_library_order".to_string(),
                queries: r#"
DROP INDEX timeline_entries_order;
CREATE INDEX timeline_entries_date ON timeline_entries (date DESC, library_id, path);
"#
                .to_string(),
            },
            MigrationRequest {
                // Hold the per-month counts per kind and whether the Entry is inside an archive, recounted from the rows without
                // aggregating again. The triggers of the old key are dropped here, including on a new file, which has none yet,
                // and `TRIGGERS` creates the new ones after the migrations.
                name: "2026-11-23_timeline_month_counts_by_kind".to_string(),
                queries: r#"
DROP TRIGGER IF EXISTS timeline_entries_insert;
DROP TRIGGER IF EXISTS timeline_entries_delete;
DROP TRIGGER IF EXISTS timeline_entries_update;
CREATE TABLE timeline_month_counts (
    library_id TEXT NOT NULL,
    month TEXT NOT NULL,
    kind TEXT NOT NULL,
    inside_archive INTEGER NOT NULL,
    count INTEGER NOT NULL,
    PRIMARY KEY (library_id, month, kind, inside_archive)
) WITHOUT ROWID;
INSERT INTO timeline_month_counts (library_id, month, kind, inside_archive, count)
SELECT library_id, substr(date, 1, 7), kind, path <> file_path, COUNT(*) FROM timeline_entries
GROUP BY library_id, substr(date, 1, 7), kind, path <> file_path;
DROP TABLE timeline_months;
ALTER TABLE timeline_month_counts RENAME TO timeline_months;
"#
                .to_string(),
            },
        ]
    }
}
