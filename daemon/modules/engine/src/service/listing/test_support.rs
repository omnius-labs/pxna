//! Fixtures that the tests of several modules share.

use std::path::Path;

use jiff::Timestamp;

use omnius_core_base::clock::{Clock, FakeClockUtc};

use crate::{
    core::work::WorkBudget,
    model::{EntryForm, EntryMetadata},
};

use super::*;

pub fn entry(name: &str) -> Entry {
    file(name, false)
}

pub fn file(name: &str, archive: bool) -> Entry {
    Entry::new(format!("/{name}"), name.to_string(), EntryMetadata::new(0, false), EntryForm::File { archive })
}

pub fn folder(name: &str) -> Entry {
    Entry::new(format!("/{name}"), name.to_string(), EntryMetadata::new(0, false), EntryForm::Folder { has_children: None })
}

/// What a walk that read no archive returns for `entries`.
pub fn walked(entries: Vec<Entry>) -> ListingEntries {
    ListingEntries {
        entries: entries.into_iter().map(ListedEntry::new).collect(),
        truncated: false,
        indexed: false,
        read_archives: false,
    }
}

/// The location `value` names: a Library id and the path after it as given, such as `photos/2025`.
pub fn place(value: &str) -> Place {
    let (library_id, path) = value.split_at(value.find('/').unwrap_or(value.len()));
    Place::new(library_id, path)
}

pub fn location(value: &str) -> ScopeLocation {
    ScopeLocation::from_request(&place(value)).unwrap()
}

/// The texts `place` reads back as `locations`.
pub fn values(locations: &[ScopeLocation]) -> Vec<String> {
    locations.iter().map(|location| format!("{}{}", location.library_id(), location.given_path())).collect()
}

pub fn scope(locations: &[&str], recursive: bool, inside_archives: bool) -> Scope {
    Scope::new(locations.iter().map(|value| location(value)).collect(), recursive, inside_archives).unwrap()
}

/// What a test says about a `listEntries` request. The rest of the request is as a client leaves it out.
#[derive(Clone, Copy, Default)]
pub struct Conditions<'a> {
    pub recursive: bool,
    pub inside_archives: bool,
    pub include_hidden: bool,
    pub folders_first: bool,
    pub query: Option<&'a str>,
    pub rating: Option<&'a str>,
    pub tags: &'a [&'a str],
    pub kinds: &'a [&'a str],
    pub sort: Option<&'a str>,
    pub order: Option<&'a str>,
    pub offset: u64,
    pub limit: Option<u32>,
}

impl Conditions<'_> {
    pub fn request(&self) -> ListRequest {
        let strings = |values: &[&str]| Some(values.iter().map(|value| value.to_string()).collect());
        ListRequest {
            scope: ScopeRequest {
                recursive: Some(self.recursive),
                inside_archives: Some(self.inside_archives),
                ..ScopeRequest::new(vec![place("test/")])
            },
            filter: Some(FilterRequest {
                query: self.query.map(str::to_string),
                rating: self.rating.map(str::to_string),
                tags: strings(self.tags),
                kinds: strings(self.kinds),
            }),
            options: Some(ListRequestOptions {
                folders_first: Some(self.folders_first),
                include_hidden: Some(self.include_hidden),
                fields: None,
            }),
            sort: self.sort.map(str::to_string),
            order: self.order.map(str::to_string),
            page: Some(PageRequest {
                offset: Some(self.offset),
                limit: self.limit,
                ..PageRequest::new(PageKind::Offset)
            }),
        }
    }

    pub fn options(&self) -> ListOptions {
        ListOptions::from_entries(&self.request()).unwrap()
    }
}

/// The time the tests of snapshots start at.
pub fn clock() -> Arc<FakeClockUtc> {
    Arc::new(FakeClockUtc::new(Timestamp::from_second(1_800_000_000).unwrap()))
}

/// Snapshots over a state directory of their own, which lives as long as the first value.
pub async fn snapshots(config: ListingConfig, clock: Arc<dyn Clock + Send + Sync>) -> (tempfile::TempDir, Arc<ListingSnapshots>) {
    let dir = tempfile::tempdir().unwrap();
    let snapshots = ListingSnapshots::open(config, clock, dir.path(), Arc::new(WorkBudget::default())).await;
    (dir, snapshots)
}

/// The snapshot of `entries` as the listing of `path` of `library`.
pub async fn snapshot(snapshots: &Arc<ListingSnapshots>, library: &str, path: &str, entries: ListingEntries) -> Arc<ListingSnapshot> {
    let key = SnapshotKey::new(library, path, &Conditions::default().options()).unwrap();
    snapshots.get_or_scan(key, None, move || async move { Ok(entries) }).await.unwrap()
}

pub fn invalidation(library: &str, path: &str) -> ListingInvalidation {
    let mut invalidation = ListingInvalidation::default();
    invalidation.include_entry(library, path).unwrap();
    invalidation
}

pub fn write_7z(path: &Path, entries: &[(&str, &[u8])]) -> testresult::TestResult {
    let mut writer = sevenz_rust2::ArchiveWriter::create(path)?;
    writer.push_archive_entries(
        entries.iter().map(|(name, _)| sevenz_rust2::ArchiveEntry::new_file(name)).collect(),
        entries
            .iter()
            .map(|(_, bytes)| sevenz_rust2::SourceReader::new(std::io::Cursor::new(bytes.to_vec())))
            .collect(),
    )?;
    writer.finish()?;
    Ok(())
}

/// `pack.7z` under `library`, with a nested archive that holds another: three archive files deep.
pub fn write_nested_archives(library: &Path) -> testresult::TestResult {
    let scratch = library.parent().expect("the library has a parent").join("scratch");
    std::fs::create_dir_all(&scratch)?;
    write_7z(&scratch.join("deeper.7z"), &[("d.txt", b"d")])?;
    write_7z(&scratch.join("nested.7z"), &[("c.png", b"c"), ("deeper.7z", &std::fs::read(scratch.join("deeper.7z"))?)])?;
    write_7z(
        &library.join("pack.7z"),
        &[("a.txt", b"a"), ("dir/b.png", b"b"), ("nested.7z", &std::fs::read(scratch.join("nested.7z"))?)],
    )?;
    Ok(())
}
