pub struct NameSchema;

impl NameSchema {
    /// Bump this when the schema changes. A file with another version is derived state and is discarded.
    pub const VERSION: i64 = 2;

    /// The tables of the name index.
    ///
    /// `name_entries` holds every Entry by its parent folder's id and its own name, and `name_folders` holds the path of each folder once,
    /// so a path is not repeated for every Entry under it. A folder's id in `name_folders` is the id of its own row in `name_entries`.
    /// A Library's root has a row of its own with parent 0 and the Library's id as its name.
    /// An archive keeps its kind as an Entry and also has a folder row, under which its folders and Entries are held. `name_folders.archive` is 1 for the
    /// folder row of an archive and of every folder under one, so a query that does not read the insides of archives can leave them out.
    /// `name_archives` records the `ArchiveIdentity` of each archive file whose insides the index holds, apart from the timeline index.
    /// `norm` is the normalized name, or NULL when it equals `name`. The trigram table is contentless: it holds only the trigrams of the normalized names.
    pub const TABLES: &[&str] = &[
        r#"
CREATE TABLE IF NOT EXISTS name_entries (
    id INTEGER PRIMARY KEY,
    parent_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    norm TEXT,
    kind INTEGER NOT NULL,
    generation INTEGER NOT NULL
)
"#,
        "CREATE UNIQUE INDEX IF NOT EXISTS name_entries_key ON name_entries (parent_id, name)",
        r#"
CREATE TABLE IF NOT EXISTS name_folders (
    id INTEGER PRIMARY KEY,
    library_id TEXT NOT NULL,
    path TEXT NOT NULL,
    archive INTEGER NOT NULL DEFAULT 0
)
"#,
        "CREATE UNIQUE INDEX IF NOT EXISTS name_folders_path ON name_folders (library_id, path)",
        r#"
CREATE TABLE IF NOT EXISTS name_archives (
    library_id TEXT NOT NULL,
    path TEXT NOT NULL,
    identity TEXT NOT NULL,
    PRIMARY KEY (library_id, path)
) WITHOUT ROWID
"#,
        r#"
CREATE TABLE IF NOT EXISTS name_libraries (
    library_id TEXT NOT NULL PRIMARY KEY,
    usable_generation INTEGER NOT NULL
) WITHOUT ROWID
"#,
        r#"
CREATE TABLE IF NOT EXISTS name_scans (
    library_id TEXT NOT NULL PRIMARY KEY,
    generation INTEGER NOT NULL
) WITHOUT ROWID
"#,
        "CREATE VIRTUAL TABLE IF NOT EXISTS name_fts USING fts5(norm, content='', contentless_delete=1, tokenize='trigram case_sensitive 1')",
    ];
}
