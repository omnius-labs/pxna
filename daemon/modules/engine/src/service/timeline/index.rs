use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

use jiff::Timestamp;

use crate::prelude::*;
use repo::{DatedEntry, RowSide, TimelineRepo};

use super::{TimelineBatch, TimelineCursor, TimelineFileVersion, TimelineListedRow, TimelineReading, TimelineRow, TimelineZone, reading::TimelineSource};

mod repo;

/// How many timeline dates are converted to another time zone in one transaction.
const REZONE_BATCH: usize = 500;

/// The timeline index, which holds the Entries of the timeline, the local files they belong to, the counts per month, and the state of aggregation.
///
/// It decides what a reading of several locations with exclusion patterns comes to, and `TimelineRepo` runs the SQL.
pub struct TimelineIndex {
    repo: TimelineRepo,
}

impl TimelineIndex {
    pub(crate) async fn open(dir: &Path) -> Result<Self> {
        Ok(Self {
            repo: TimelineRepo::open(dir).await?,
        })
    }

    // ---- State of aggregation ----

    /// The current generation, which is 0 when no full aggregation has begun.
    pub async fn generation(&self, library: &str) -> Result<i64> {
        Ok(self.repo.generation(library).await?.unwrap_or(0))
    }

    /// Begins a full aggregation and returns its generation.
    pub(crate) async fn begin_scan(&self, library: &str) -> Result<i64> {
        self.repo.begin_scan(library).await
    }

    pub(crate) async fn complete_scan(&self, library: &str, at: Timestamp) -> Result<()> {
        self.repo.complete_scan(library, at).await
    }

    /// When the last full aggregation finished.
    pub async fn completed_at(&self, library: &str) -> Result<Option<Timestamp>> {
        self.repo.completed_at(library).await
    }

    /// Whether the index holds any file of the Library.
    pub async fn has_files(&self, library: &str) -> Result<bool> {
        self.repo.has_files(library).await
    }

    // ---- Writing ----

    /// The versions of the files at `paths` when they were read. A file that the index does not hold is not in the result.
    pub async fn versions(&self, library: &str, paths: &[String]) -> Result<HashMap<String, TimelineFileVersion>> {
        self.repo.versions(library, paths).await
    }

    /// Writes the results of aggregation at once. A generation older than the current one is recorded as the current one.
    pub(crate) async fn apply(&self, library: &str, generation: i64, batch: &TimelineBatch) -> Result<()> {
        self.repo.apply(library, generation, batch).await
    }

    /// Deletes the files at `path` and under it with their Entries.
    pub(crate) async fn remove(&self, library: &str, path: &str) -> Result<()> {
        self.repo.remove(library, path).await
    }

    /// Moves the files at `src` and under it, with their Entries, to `dst`, replacing what is there. They are unconfirmed until a range aggregation
    /// decides again whether the timeline takes them and records a generation, and `sweep` deletes the ones that none confirmed.
    ///
    /// Returns the Library-relative paths of the moved archives that were read to the end. An `ArchiveIdentity` depends on the path, so the caller
    /// computes it again. An unfinished archive is not among them, and stays to be read again.
    pub(crate) async fn rename(&self, library: &str, src: &str, dst: &str) -> Result<Vec<String>> {
        self.repo.rename(library, src, dst).await
    }

    /// Records the identity of an archive that was read to the end. An unfinished archive stays unfinished.
    pub(crate) async fn set_archive_identity(&self, library: &str, path: &str, identity: &str) -> Result<()> {
        self.repo.set_archive_identity(library, path, identity).await
    }

    /// Deletes the files in the scanned range that the aggregation did not see, with their Entries. A full aggregation keeps the files moved while it
    /// ran, and a range aggregation (`scoped`) deletes the moved files that it did not confirm.
    pub(crate) async fn sweep(&self, library: &str, scope: &str, generation: i64, scoped: bool) -> Result<()> {
        self.repo.sweep(library, scope, generation, scoped).await
    }

    // ---- Date rules and time zone ----

    /// When the date detection rules differ from the recorded ones, delete every Library's rows so the next aggregation rereads them.
    ///
    /// A missing record means the rows were indexed by a version without date rules. If rules are configured now,
    /// those rows must be reread even though there is nothing to compare the new list against.
    pub(crate) async fn reset_for_date_rules(&self, rules: &str, has_rules: bool) -> Result<()> {
        let recorded = self.repo.date_rules().await?;
        if recorded.as_deref() == Some(rules) {
            return Ok(());
        }
        self.repo.set_date_rules(rules, recorded.is_some() || has_rules).await
    }

    /// When the timeline dates are in another time zone than `zone`, converts every one that has its original instant, and records the zone.
    pub(crate) async fn rezone(&self, zone: &TimelineZone) -> Result<()> {
        let recorded = self.repo.time_zone().await?;
        if recorded.as_deref() == Some(zone.name()) {
            return Ok(());
        }
        if recorded.is_some() {
            self.convert_dates(zone).await?;
        }
        self.repo.set_time_zone(zone.name()).await
    }

    async fn convert_dates(&self, zone: &TimelineZone) -> Result<()> {
        let mut last: Option<DatedEntry> = None;
        loop {
            let entries = self.repo.dates_with_instant(last.as_ref(), REZONE_BATCH).await?;
            let Some(tail) = entries.last().cloned() else {
                return Ok(());
            };
            let converted = entries
                .into_iter()
                .filter_map(|entry| {
                    let date = entry.date.in_zone(zone);
                    (date.text() != entry.date.text()).then_some(DatedEntry { date, ..entry })
                })
                .collect::<Vec<_>>();
            self.repo.update_dates(&converted).await?;
            last = Some(tail);
        }
    }

    // ---- Reading ----

    /// The number of rows of `reading` in each month, newest month first, without the months that have none. `reading` has at least one location.
    ///
    /// For whole Libraries these are the counts that the index holds. Otherwise the rows that the same reading returns are counted, which costs the rows
    /// under the locations, so the locations must not overlap, since a row two locations read would be counted twice.
    pub async fn count_months(&self, reading: &TimelineReading) -> Result<Vec<(String, u64)>> {
        let mut months = BTreeMap::<String, u64>::new();
        for source in reading.sources()? {
            let counts = if reading.is_whole_libraries() {
                self.repo.held_month_counts(&source).await?
            } else if source.has_excludes() {
                self.count_included_rows(&source).await?
            } else {
                self.repo.counted_month_counts(&source).await?
            };
            for (month, count) in counts {
                *months.entry(month).or_default() += count;
            }
        }
        Ok(months.into_iter().rev().filter(|(_, count)| *count > 0).collect())
    }

    /// Counts the rows that the patterns of `source` do not leave out, by reading the path of every row.
    async fn count_included_rows(&self, source: &TimelineSource) -> Result<Vec<(String, u64)>> {
        let mut months = BTreeMap::<String, u64>::new();
        for (month, library, path) in self.repo.months_of_rows(source).await? {
            if !source.is_excluded(&library, &path) {
                *months.entry(month).or_default() += 1;
            }
        }
        Ok(months.into_iter().collect())
    }

    /// The rows of `paths` in `library`, by path. A path without a row is not in the result.
    pub async fn rows_of(&self, library: &str, paths: &[String]) -> Result<HashMap<String, TimelineRow>> {
        let rows = self.repo.rows_of(library, paths).await?;
        Ok(rows.into_iter().map(|row| (row.path.clone(), row)).collect())
    }

    /// The rows of `reading` older than `cursor`, or the newest rows without one, newest first, at most `limit`. `reading` has at least one location.
    pub async fn older_rows(&self, reading: &TimelineReading, cursor: Option<&TimelineCursor>, limit: usize) -> Result<Vec<TimelineListedRow>> {
        self.nearest_rows(reading, cursor.map_or(RowSide::Newest, RowSide::OlderThan), limit).await
    }

    /// The `limit` rows of `reading` newer than `cursor` that are nearest to it, newest first.
    pub async fn newer_rows(&self, reading: &TimelineReading, cursor: &TimelineCursor, limit: usize) -> Result<Vec<TimelineListedRow>> {
        self.nearest_rows(reading, RowSide::NewerThan(cursor), limit).await
    }

    /// The rows of `reading` dated before `date`, newest first, at most `limit`.
    pub async fn older_than_date_rows(&self, reading: &TimelineReading, date: &str, limit: usize) -> Result<Vec<TimelineListedRow>> {
        self.nearest_rows(reading, RowSide::OlderThanDate(date), limit).await
    }

    /// The row at `path` of `library` when `reading` reads it.
    pub async fn row_of(&self, reading: &TimelineReading, library: &str, path: &str) -> Result<Option<TimelineListedRow>> {
        for source in reading.sources()? {
            if let Some(row) = self.repo.row(&source, library, path).await?
                && !source.is_excluded(library, path)
            {
                return Ok(Some(row));
            }
        }
        Ok(None)
    }

    /// Whether `reading` has a row newer than `cursor`.
    pub async fn exists_newer(&self, reading: &TimelineReading, cursor: &TimelineCursor) -> Result<bool> {
        self.exists(reading, RowSide::NewerThan(cursor)).await
    }

    /// Whether `reading` has a row older than `cursor`.
    pub async fn exists_older(&self, reading: &TimelineReading, cursor: &TimelineCursor) -> Result<bool> {
        self.exists(reading, RowSide::OlderThan(cursor)).await
    }

    async fn exists(&self, reading: &TimelineReading, side: RowSide<'_>) -> Result<bool> {
        for source in reading.sources()? {
            if !self.included_rows(&source, side, 1).await?.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The `limit` rows on `side` that are nearest to its position, merged from every source of `reading`, newest first.
    async fn nearest_rows(&self, reading: &TimelineReading, side: RowSide<'_>, limit: usize) -> Result<Vec<TimelineListedRow>> {
        let mut rows = Vec::new();
        for source in reading.sources()? {
            rows.extend(self.included_rows(&source, side, limit).await?);
        }
        let mut rows = TimelineListedRow::merge(rows);
        match side {
            // The nearest of the newer rows are the oldest of them, which are last.
            RowSide::NewerThan(_) => {
                rows.drain(..rows.len().saturating_sub(limit));
            }
            RowSide::Newest | RowSide::OlderThan(_) | RowSide::OlderThanDate(_) => rows.truncate(limit),
        }
        Ok(rows)
    }

    /// The `limit` rows of `source` on `side` that its patterns do not leave out, nearest first.
    ///
    /// The patterns are applied after the rows are read, so when they leave too few, twice as many rows are read until there are enough or no more.
    async fn included_rows(&self, source: &TimelineSource, side: RowSide<'_>, limit: usize) -> Result<Vec<TimelineListedRow>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut read_limit = limit;
        loop {
            let read = self.repo.rows(source, side, read_limit).await?;
            let is_exhausted = read.len() < read_limit;
            let included = read
                .into_iter()
                .filter(|listed| !source.is_excluded(&listed.library, &listed.row.path))
                .take(limit)
                .collect::<Vec<_>>();
            if included.len() >= limit || is_exhausted {
                return Ok(included);
            }
            read_limit = read_limit.saturating_mul(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use testresult::TestResult;

    use crate::service::{
        listing::ExcludePatterns,
        timeline::{TimelineDate, TimelineKind, TimelineLocation},
    };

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

    async fn index(dir: &tempfile::TempDir) -> Result<TimelineIndex> {
        TimelineIndex::open(dir.path()).await
    }

    async fn insert_into(index: &TimelineIndex, library: &str, rows: &[TimelineRow]) -> Result<()> {
        let mut batch = TimelineBatch::default();
        for row in rows {
            if !batch.files.iter().any(|(path, _)| path == &row.file_path) {
                batch.replaced.push(row.file_path.clone());
                batch.files.push((row.file_path.clone(), TimelineFileVersion::Media { size: 1, modified_ns: 1 }));
            }
            batch.rows.push(row.clone());
        }
        index.apply(library, 1, &batch).await
    }

    fn location(library: &str, path: &str) -> TimelineLocation {
        TimelineLocation::new(library, path, false)
    }

    fn archive_location(library: &str, path: &str) -> TimelineLocation {
        TimelineLocation::new(library, path, true)
    }

    /// The Library and the path of every row, as `library:path`.
    fn listed(rows: &[TimelineListedRow]) -> Vec<String> {
        rows.iter().map(|listed| format!("{}:{}", listed.library, listed.row.path)).collect()
    }

    fn reading(locations: Vec<TimelineLocation>, recursive: bool, inside_archives: bool, kinds: Vec<TimelineKind>) -> TimelineReading {
        TimelineReading::new(locations, recursive, inside_archives, kinds)
    }

    /// Two Libraries with folders, an archive that holds a nested archive, images, and videos. `a` and `b` have rows of the same path and
    /// timeline date, and `/f2` is a folder whose name locations with `/f`.
    async fn scope_index(dir: &tempfile::TempDir) -> Result<TimelineIndex> {
        let index = index(dir).await?;
        insert_into(
            &index,
            "a",
            &[
                row("/top1.jpg", "/top1.jpg", "2024-03-10T00:00:00"),
                video("/top2.mp4", "/top2.mp4", "2024-03-09T00:00:00"),
                row("/f/p1.jpg", "/f/p1.jpg", "2024-03-08T00:00:00"),
                video("/f/q.mp4", "/f/q.mp4", "2024-03-07T00:00:00"),
                row("/f/sub/p2.jpg", "/f/sub/p2.jpg", "2024-03-06T00:00:00"),
                row("/f/pack.zip/i1.jpg", "/f/pack.zip", "2024-03-05T00:00:00"),
                row("/f/pack.zip/nested.7z/n1.jpg", "/f/pack.zip", "2024-03-04T00:00:00"),
                row("/g/x.jpg", "/g/x.jpg", "2024-03-03T00:00:00"),
                video("/f/pack.zip/dir/i2.mp4", "/f/pack.zip", "2024-03-02T00:00:00"),
                row("/f2/other.jpg", "/f2/other.jpg", "2024-03-01T00:00:00"),
            ],
        )
        .await?;
        insert_into(
            &index,
            "b",
            &[
                row("/top1.jpg", "/top1.jpg", "2024-03-10T00:00:00"),
                row("/f/p1.jpg", "/f/p1.jpg", "2024-03-08T00:00:00"),
                row("/y.zip/z.jpg", "/y.zip", "2024-02-20T00:00:00"),
            ],
        )
        .await?;
        Ok(index)
    }

    async fn read_all(index: &TimelineIndex, reading: &TimelineReading) -> Result<Vec<String>> {
        Ok(listed(&index.older_rows(reading, None, 100).await?))
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    /// Compatibility: an index written before date rules has no record of them, as a new one has none.
    #[tokio::test]
    async fn reset_for_date_rules_clears_rows_when_the_record_is_missing() -> TestResult {
        for (rules, has_rules, kept) in [("[]", false, 1), (r#"[{"path":"**"}]"#, true, 0)] {
            let dir = tempfile::tempdir()?;
            let index = index(&dir).await?;
            insert_into(&index, "lib", &[row("/a.jpg", "/a.jpg", "2024-01-01T00:00:00")]).await?;

            index.reset_for_date_rules(rules, has_rules).await?;
            let whole = reading(vec![location("lib", "/")], true, true, vec![]);
            assert_eq!(read_all(&index, &whole).await?.len(), kept, "{rules}");
            assert_eq!(index.count_months(&whole).await?.len(), kept, "{rules}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_folder_start_reads_the_rows_under_its_path() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = scope_index(&dir).await?;
        let folder = vec![location("a", "/f")];

        assert_eq!(
            read_all(&index, &reading(folder.clone(), true, false, vec![])).await?,
            strings(&["a:/f/p1.jpg", "a:/f/q.mp4", "a:/f/sub/p2.jpg"]),
            "no Entry inside an archive without insideArchives, and nothing of `/f2`"
        );
        assert_eq!(
            read_all(&index, &reading(folder.clone(), true, true, vec![])).await?,
            strings(&[
                "a:/f/p1.jpg",
                "a:/f/q.mp4",
                "a:/f/sub/p2.jpg",
                "a:/f/pack.zip/i1.jpg",
                "a:/f/pack.zip/nested.7z/n1.jpg",
                "a:/f/pack.zip/dir/i2.mp4",
            ])
        );
        // Direct children only: the insides of an archive among them are descendants, with or without insideArchives.
        for inside_archives in [false, true] {
            assert_eq!(
                read_all(&index, &reading(folder.clone(), false, inside_archives, vec![])).await?,
                strings(&["a:/f/p1.jpg", "a:/f/q.mp4"])
            );
        }
        assert_eq!(read_all(&index, &reading(folder, false, true, vec![TimelineKind::Video])).await?, strings(&["a:/f/q.mp4"]));
        // The direct children of a root, and a location given with a trailing `/` in another Library.
        assert_eq!(
            read_all(&index, &reading(vec![location("a", "/")], false, true, vec![])).await?,
            strings(&["a:/top1.jpg", "a:/top2.mp4"])
        );
        assert_eq!(
            read_all(&index, &reading(vec![location("b", "/f/")], true, false, vec![])).await?,
            strings(&["b:/f/p1.jpg"])
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_row_is_found_only_by_a_reading_that_reads_it() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = scope_index(&dir).await?;
        let folder = reading(vec![location("a", "/f")], true, false, vec![TimelineKind::Image]);
        assert!(index.row_of(&folder, "a", "/f/sub/p2.jpg").await?.is_some());
        for (library, path) in [
            ("a", "/f/q.mp4"),           // another kind
            ("a", "/f/pack.zip/i1.jpg"), // inside an archive the Scope does not read
            ("a", "/top1.jpg"),          // outside the location
            ("b", "/f/p1.jpg"),          // in another Library
            ("a", "/missing.jpg"),       // not a row
        ] {
            assert_eq!(index.row_of(&folder, library, path).await?, None, "{library}{path}");
        }
        let archive = reading(vec![archive_location("a", "/f/pack.zip")], true, false, vec![]);
        assert!(index.row_of(&archive, "a", "/f/pack.zip/nested.7z/n1.jpg").await?.is_some());
        Ok(())
    }

    /// Regression: the rows nearest to the cursor were dropped when excluded rows made the reading read more than a page.
    #[tokio::test]
    async fn newer_rows_are_the_nearest_ones_when_rows_between_them_are_excluded() -> TestResult {
        let dir = tempfile::tempdir()?;
        let index = index(&dir).await?;
        let rows = (1..=6)
            .map(|day| {
                let path = if day == 2 { "/skip/2.jpg".to_string() } else { format!("/{day}.jpg") };
                row(&path, &path, &format!("2024-01-0{day}T00:00:00"))
            })
            .collect::<Vec<_>>();
        insert_into(&index, "lib", &rows).await?;
        let excludes = HashMap::from([("lib".to_string(), ExcludePatterns::parse(&["skip".to_string()])?)]);
        let reading = reading(vec![location("lib", "/")], true, true, vec![]).with_excludes(excludes);
        let oldest = TimelineCursor {
            date: "2024-01-01T00:00:00".to_string(),
            library: "lib".to_string(),
            path: "/1.jpg".to_string(),
        };

        assert_eq!(listed(&index.newer_rows(&reading, &oldest, 2).await?), strings(&["lib:/4.jpg", "lib:/3.jpg"]));
        Ok(())
    }
}
