use crate::model::{Entry, EntryType};
use crate::service::WorkClass;
use std::{cmp::Ordering, path::Path, time::Instant};

use futures::StreamExt as _;
use jiff::Timestamp;
use tracing::{Instrument as _, Span, field::Empty};
use unicode_normalization::UnicodeNormalization as _;

use std::{collections::HashSet, sync::Arc};

use crate::{
    model::{FsEntryDetail, NaturalOrder, Rating},
    perf_span,
    service::{MediaKind, RatingTagService, ResolvedStoragePath, StorageService},
};

use crate::{prelude::*, service::library::EntryConverter};

mod config;
mod exclude;
mod kind;
mod merge;
mod name_index;
mod page;
mod request;
mod scope;
mod scope_results;
mod snapshot;
mod summary;
#[cfg(test)]
pub(crate) mod test_support;
mod timeline_order;

pub use config::*;
pub use exclude::*;
pub use kind::*;
pub use merge::*;
pub use name_index::*;
pub use page::*;
pub use request::*;
pub use scope::*;
pub use scope_results::*;
pub use snapshot::*;
pub use summary::*;
pub use timeline_order::*;

const DEFAULT_LIST_LIMIT: u32 = 200;
const MAX_LIST_LIMIT: u32 = 1000;

/// 一覧の走査、絞り込み、並べ替え、ページの指定。
#[derive(Debug, Clone)]
pub struct ListOptions {
    recursive: bool,
    include_hidden: bool,
    /// Only the folders and archives, which the summary for the tree asks for.
    folders_only: bool,
    sort: ListSort,
    filter: NameFilter,
    marks: MarkFilter,
    selection: MarkSelection,
    /// The kinds the Filter names. Empty when it names none.
    kinds: EntryKinds,
    /// Whether the Scope reads the insides of archives, which a listing of direct children does not use.
    inside_archives: bool,
    /// Whether the listing is read in timeline-date order, which `sort` does not name: it keeps the name order the snapshots of a location with a condition are built and matched with.
    timeline: bool,
    /// The exclusion patterns that apply to the location this listing is built for.
    excludes: ExcludePatterns,
    offset: u64,
    limit: usize,
}

impl ListOptions {
    /// The conditions of `listEntries`. Hidden Entries are included only with `includeHidden`, and the Filter's kinds and the Scope's reading of archives apply.
    ///
    /// A page is cut by `offset` in every order except `timeline_date`, and by cursor in it. `sort` of `timeline_date` reads the timeline in descending order only,
    /// so an ascending `order`, `foldersFirst`, `includeHidden`, an `offset` page, and `offset` with it are `InvalidInput`.
    pub fn from_entries(request: &ListRequest) -> Result<Self> {
        let timeline = request.sort.as_deref() == Some("timeline_date");
        let listing = request.options.as_ref();
        let folders_first = listing.and_then(|options| options.folders_first);
        let include_hidden = listing.and_then(|options| options.include_hidden).unwrap_or(false);
        let page = request.page.as_ref();
        let cursor = match page.map(|page| &page.kind) {
            Some(PageKind::Cursor) => true,
            Some(PageKind::Offset) => false,
            None => timeline,
        };
        let sort = if timeline {
            if request.order.as_deref().is_some_and(|order| order != "desc") {
                return Err(Error::new(ErrorKind::InvalidInput).with_message("timeline_date is read in descending order only"));
            }
            if folders_first.is_some() {
                return Err(Error::new(ErrorKind::InvalidInput).with_message("foldersFirst cannot be given with sort=timeline_date"));
            }
            if include_hidden {
                return Err(Error::new(ErrorKind::InvalidInput).with_message("includeHidden cannot be given with sort=timeline_date"));
            }
            if !cursor {
                return Err(Error::new(ErrorKind::InvalidInput).with_message("a page in timeline_date order is a cursor page"));
            }
            if page.is_some_and(|page| page.offset.is_some()) {
                return Err(Error::new(ErrorKind::InvalidInput).with_message("offset cannot be given with sort=timeline_date"));
            }
            ListSort::parse(None, None, false)?
        } else {
            if cursor {
                return Err(Error::new(ErrorKind::InvalidInput).with_message("a page is a cursor page only with sort=timeline_date"));
            }
            ListSort::parse(request.sort.as_deref(), request.order.as_deref(), folders_first.unwrap_or(false))?
        };
        let mut options = Self::scoped_request(&request.scope, request.filter.as_ref(), sort)?;
        options.include_hidden = include_hidden;
        options.offset = page.and_then(|page| page.offset).unwrap_or(0);
        options.limit = Self::parse_limit(page.and_then(|page| page.limit))?;
        options.timeline = timeline;
        Ok(options)
    }

    /// The conditions of the per-month counts of `listEntries`: the Scope's choices and the Filter, with no sort or page.
    pub fn from_entry_months(request: &MonthsRequest) -> Result<Self> {
        let mut options = Self::scoped_request(&request.scope, request.filter.as_ref(), ListSort::parse(None, None, false)?)?;
        options.timeline = true;
        Ok(options)
    }

    fn scoped_request(scope: &ScopeRequest, filter: Option<&FilterRequest>, sort: ListSort) -> Result<Self> {
        let (query, rating, tags, kinds) = match filter {
            Some(filter) => (
                filter.query.as_deref(),
                filter.rating.as_deref(),
                filter.tags.as_deref().unwrap_or_default(),
                filter.kinds.as_deref().unwrap_or_default(),
            ),
            None => (None, None, Default::default(), Default::default()),
        };
        let tags = tags.iter().map(|tag| tag.as_str()).collect::<Vec<_>>();
        let kinds = kinds.iter().map(|kind| EntryKind::parse(kind)).collect::<Result<Vec<_>>>()?;
        Ok(Self {
            recursive: scope.recursive.unwrap_or(false),
            include_hidden: false,
            folders_only: false,
            sort,
            filter: NameFilter::new(query.unwrap_or_default()),
            marks: MarkFilter::parse(rating, &tags)?,
            selection: MarkSelection::default(),
            kinds: EntryKinds::of(kinds),
            inside_archives: scope.inside_archives.unwrap_or(false),
            timeline: false,
            excludes: ExcludePatterns::default(),
            offset: 0,
            limit: DEFAULT_LIST_LIMIT as usize,
        })
    }

    /// The listing of one location, which leaves out what its patterns match.
    pub fn with_excludes(mut self, excludes: ExcludePatterns) -> Self {
        self.excludes = excludes;
        self
    }

    /// The exclusion patterns the listing leaves out.
    pub fn excludes(&self) -> &ExcludePatterns {
        &self.excludes
    }

    /// Whether the listing is read in timeline-date order.
    pub fn is_timeline(&self) -> bool {
        self.timeline
    }

    /// The most Entries of a page.
    pub fn limit(&self) -> usize {
        self.limit
    }

    pub fn recursive(&self) -> bool {
        self.recursive
    }

    /// Whether the Scope reads the insides of archives. Without `recursive` it changes nothing, so it is false then.
    pub fn inside_archives(&self) -> bool {
        self.inside_archives && self.recursive
    }

    /// The kinds this listing keeps, when its Entries `read_archives` like folders or not.
    ///
    /// A Filter that names kinds keeps exactly those. Without any, a recursive listing keeps every kind except folders, and also except archives that it read like
    /// folders, and a listing of direct children keeps every kind.
    pub fn kept_kinds(&self, read_archives: bool) -> EntryKinds {
        if !self.kinds.is_empty() {
            return self.kinds;
        }
        if !self.recursive {
            return EntryKinds::all();
        }
        let kept = EntryKinds::all().without(EntryKind::Folder);
        if read_archives { kept.without(EntryKind::Archive) } else { kept }
    }

    /// The conditions the name index answers this listing from, if it is a listing the index can answer: a recursive one without hidden Entries,
    /// with a name, rating, or tag condition, or whose Scope reads the insides of archives. Whether the location is local and the index is usable is for the caller to check.
    pub fn index_conditions(&self) -> Option<IndexConditions> {
        if !self.recursive || self.include_hidden || (self.filter.terms.is_empty() && !self.marks.is_active() && !self.inside_archives()) {
            return None;
        }
        Some(IndexConditions {
            terms: self.filter.terms.clone(),
            marks: format!("{:?}", self.marks),
            selection: self.selection.clone(),
            // An answer from the index with the insides reads archives like folders, and one without does not.
            kinds: self.kept_kinds(self.inside_archives()),
            inside_archives: self.inside_archives(),
        })
    }

    /// What decides which Entries of a snapshot match this listing, for the order in timeline-date order that the snapshot keeps: the name terms, the rating and tag
    /// condition with the version of ratings and tags its selection was read at, the kinds, and the insides choice, as the key of an answer from the name index holds them.
    /// `read_archives` is whether the snapshot's Entries include the insides of archives.
    pub fn timeline_key(&self, read_archives: bool) -> IndexKey {
        IndexKey {
            terms: self.filter.terms.clone(),
            marks: format!("{:?}", self.marks),
            version: self.selection.active,
            kinds: self.kept_kinds(read_archives),
            inside_archives: self.inside_archives(),
        }
    }

    /// The kinds the Filter names, which are none when it names none.
    pub fn kinds(&self) -> EntryKinds {
        self.kinds
    }

    /// Whether the Filter has a name, rating, or tag condition.
    pub fn has_conditions(&self) -> bool {
        !self.filter.terms.is_empty() || self.marks.is_active()
    }

    /// 評価とタグでの絞り込みの指定。
    pub fn marks(&self) -> &MarkFilter {
        &self.marks
    }

    /// 絞り込みの指定をユーザの評価とタグで引いた結果を持たせる。指定がなければ何も変わらない。
    pub fn with_selection(mut self, selection: MarkSelection) -> Self {
        self.selection = selection;
        self
    }
    pub fn include_hidden(&self) -> bool {
        self.include_hidden
    }

    pub fn sort(&self) -> ListSort {
        self.sort
    }

    fn parse_limit(limit: Option<u32>) -> Result<usize> {
        let limit = limit.unwrap_or(DEFAULT_LIST_LIMIT);
        if limit == 0 || limit > MAX_LIST_LIMIT {
            return Err(Error::new(ErrorKind::InvalidInput).with_message(format!("limit must be 1-{MAX_LIST_LIMIT}: {limit}")));
        }
        Ok(limit as usize)
    }

    /// 並べ方の順の位置のうち、絞り込みの条件に合うものだけを、順を保って返す。
    pub fn matching(&self, entries: &ListingEntries, indices: &[usize]) -> Vec<usize> {
        let kept = self.kept_kinds(entries.read_archives);
        indices.iter().copied().filter(|&index| self.matches(&entries.entries[index], kept)).collect()
    }

    fn matches(&self, listed: &ListedEntry, kept: EntryKinds) -> bool {
        kept.contains(listed.kind) && self.filter.matches(&listed.name) && self.selection.matches(&listed.entry)
    }
}

/// Where the name index starts looking for the Entries that match a listing's conditions.
pub enum IndexCandidates<'a> {
    /// There is no rating or tag condition: every Entry under the location whose name matches.
    Names,
    /// These paths only, which are the good, bad, or tagged ones. They may be anywhere in the Library.
    Paths(Vec<String>),
    /// The images and videos under the location that are not in `rated` and, if given, are in `tagged`.
    Unrated { rated: &'a HashSet<String>, tagged: Option<&'a HashSet<String>> },
}

/// What identifies the Entries the name index finds for a listing: the name terms and the rating and tag condition with the version of ratings and tags it was read at.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IndexKey {
    terms: Vec<String>,
    marks: String,
    version: Option<u64>,
    kinds: EntryKinds,
    inside_archives: bool,
}

/// The conditions of a listing that the name index answers.
#[derive(Debug, Clone)]
pub struct IndexConditions {
    terms: Vec<String>,
    marks: String,
    selection: MarkSelection,
    kinds: EntryKinds,
    inside_archives: bool,
}

impl IndexConditions {
    pub fn key(&self) -> IndexKey {
        IndexKey {
            terms: self.terms.clone(),
            marks: self.marks.clone(),
            version: self.selection.active,
            kinds: self.kinds,
            inside_archives: self.inside_archives,
        }
    }

    /// The kinds of Entries to return. A rating or tag condition keeps images and videos among them, which the caller narrows them to.
    pub fn kinds(&self) -> EntryKinds {
        self.kinds
    }

    /// Whether the Entries inside archives are returned, nested archives included.
    pub fn inside_archives(&self) -> bool {
        self.inside_archives
    }

    /// The normalized name terms.
    pub fn terms(&self) -> &[String] {
        &self.terms
    }

    pub fn candidates(&self) -> IndexCandidates<'_> {
        let selection = &self.selection;
        if selection.active.is_none() {
            return IndexCandidates::Names;
        }
        match (&selection.rating, &selection.tagged) {
            (Some(RatingMatch::Outside(rated)), tagged) => IndexCandidates::Unrated { rated, tagged: tagged.as_ref() },
            (Some(RatingMatch::Among(rated)), Some(tagged)) => IndexCandidates::Paths(rated.intersection(tagged).cloned().collect()),
            (Some(RatingMatch::Among(rated)), None) => IndexCandidates::Paths(rated.iter().cloned().collect()),
            (None, Some(tagged)) => IndexCandidates::Paths(tagged.iter().cloned().collect()),
            (None, None) => IndexCandidates::Names,
        }
    }
}

/// 評価とタグでの絞り込みの指定。指定がなければ何も絞らない。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkFilter {
    rating: Option<RatingFilter>,
    /// すべてを持つ Entry を選ぶタグ。重複はない。
    tags: Vec<String>,
}

/// 評価での絞り込み。未評価は、評価していない画像と動画を選ぶ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RatingFilter {
    Rated(Rating),
    Unrated,
}

impl MarkFilter {
    pub fn parse(rating: Option<&str>, tags: &[&str]) -> Result<Self> {
        let rating = match rating {
            None => None,
            Some("good") => Some(RatingFilter::Rated(Rating::Good)),
            Some("bad") => Some(RatingFilter::Rated(Rating::Bad)),
            Some("none") => Some(RatingFilter::Unrated),
            Some(other) => return Err(Error::new(ErrorKind::InvalidInput).with_message(format!("rating must be good, bad or none: {other}"))),
        };
        let mut parsed = Vec::<String>::new();
        for tag in tags {
            let tag = crate::model::TagName::parse(tag)?.as_str().to_string();
            if !parsed.contains(&tag) {
                parsed.push(tag);
            }
        }
        Ok(Self { rating, tags: parsed })
    }

    pub fn is_active(&self) -> bool {
        self.rating.is_some() || !self.tags.is_empty()
    }

    /// ユーザの評価とタグで引いて、一覧の Entry の照合に使う集合を作る。
    pub async fn select(&self, service: &RatingTagService, user_id: &str, library_id: &str) -> Result<MarkSelection> {
        if !self.is_active() {
            return Ok(MarkSelection::default());
        }
        // 版と集合は、書き込みにはさまれずに同じ状態から読む。読んでいる間、評価とタグの書き込みは待たされる。
        let marks = service.read().await;
        let version = marks.version();
        let rating = match self.rating {
            None => None,
            Some(RatingFilter::Rated(rating)) => Some(RatingMatch::Among(marks.rated_paths(user_id, library_id, rating).await?)),
            Some(RatingFilter::Unrated) => Some(RatingMatch::Outside(marks.all_rated_paths(user_id, library_id).await?)),
        };
        let mut tagged: Option<HashSet<String>> = None;
        for tag in &self.tags {
            let paths = marks.tagged_paths(user_id, library_id, tag).await?;
            tagged = Some(match tagged {
                None => paths,
                Some(previous) => previous.intersection(&paths).cloned().collect(),
            });
        }
        Ok(MarkSelection {
            active: Some(version),
            rating,
            tagged,
        })
    }
}

#[derive(Debug, Clone)]
enum RatingMatch {
    /// この集合に含まれる Entry を選ぶ。
    Among(HashSet<String>),
    /// この集合に含まれない Entry を選ぶ。
    Outside(HashSet<String>),
}

/// 評価とタグでの絞り込みを、ユーザの評価とタグで引いた結果。
///
/// 絞り込みは画像と動画だけを選ぶ。フォルダと、画像でも動画でもないファイルは、評価もタグも付けられないので、含めない。
#[derive(Debug, Clone, Default)]
pub struct MarkSelection {
    /// 絞り込みが有効なときの、評価とタグの版。
    active: Option<u64>,
    rating: Option<RatingMatch>,
    tagged: Option<HashSet<String>>,
}

impl MarkSelection {
    fn matches(&self, entry: &Entry) -> bool {
        if self.active.is_none() {
            return true;
        }
        if MediaKind::of_name(&entry.name).is_none() || entry.kind() != EntryType::File {
            return false;
        }
        let rating = match &self.rating {
            None => true,
            Some(RatingMatch::Among(paths)) => paths.contains(&entry.path),
            Some(RatingMatch::Outside(paths)) => !paths.contains(&entry.path),
        };
        rating && self.tagged.as_ref().is_none_or(|paths| paths.contains(&entry.path))
    }

    /// 絞り込み中は、評価とタグの版を一覧の識別子に足す。書き込みをまたいで、ページが食い違わないようにする。
    fn snapshot_id(&self, snapshot: String) -> String {
        match self.active {
            Some(version) => format!("{snapshot}.m{version}"),
            None => snapshot,
        }
    }
}

/// 正規化済みの名前と、空白で区切ったすべての語を照合する。
#[derive(Debug, Clone)]
struct NameFilter {
    terms: Vec<String>,
}

impl NameFilter {
    fn new(query: &str) -> Self {
        Self {
            terms: Self::normalize(query).split_whitespace().map(str::to_string).collect(),
        }
    }
    fn normalize(name: &str) -> String {
        name.nfkc().collect::<String>().to_lowercase()
    }
    fn matches(&self, name: &str) -> bool {
        self.terms.iter().all(|term| name.contains(term))
    }
}

struct ListedEntry {
    entry: Entry,
    name: String,
    kind: EntryKind,
}

impl ListedEntry {
    fn new(entry: Entry) -> Self {
        Self {
            name: NameFilter::normalize(&entry.name),
            kind: EntryKind::of(&entry),
            entry,
        }
    }
}

/// 1 回の走査の結果。照合用の名前は Entry ごとに 1 度だけ正規化する。
pub struct ListingEntries {
    entries: Vec<ListedEntry>,
    truncated: bool,
    /// The name index answered it, so `entries` holds only the matches.
    indexed: bool,
    /// The insides of archives are among `entries`, because the index answered with them or the walk descended into archives, so an archive is not listed as one Entry of its own.
    read_archives: bool,
}

/// Whether a recursive walk reads the archives it meets like folders, which only the walk of an archive location does, for a Scope that reads their insides.
pub enum ArchiveWalk {
    /// An archive is one Entry and nothing inside it is listed.
    Skip,
    /// An archive is walked like a folder through its root, while the number of archive files on the path of its Entries is under `max_nested_depth`.
    Descend { storage: Arc<StorageService>, max_nested_depth: usize },
}

impl ArchiveWalk {
    /// The root of the archive `entry`, if the walk reads it. An archive that cannot be opened has no root here, and the walk goes on without it.
    async fn root_of(&self, entry: &crate::service::NestedFsEntry) -> Option<ResolvedStoragePath> {
        let Self::Descend { storage, max_nested_depth } = self else {
            return None;
        };
        if !matches!(entry.detail, FsEntryDetail::File { archive: true }) || entry.path.rank() >= *max_nested_depth {
            return None;
        }
        let mut path = entry.path.to_nested_path_buf();
        path.push_archive_root().ok()?;
        match storage.resolve_entry(&path, WorkClass::Foreground).await {
            Ok(root) => Some(root),
            Err(error) => {
                debug!(path = %entry.path, ?error, "listing walk: skipped an archive that cannot be opened");
                None
            }
        }
    }

    fn reads_archives(&self) -> bool {
        matches!(self, Self::Descend { .. })
    }
}

/// A folder the walk still has to read, and whether it is the root of an archive that the walk found, so that one that cannot be read is skipped and not an error.
struct WalkFolder {
    folder: ResolvedStoragePath,
    found_archive: bool,
}

impl ListingEntries {
    /// Whether `path` is excluded by one of `excludes` or is under a folder they exclude.
    pub fn is_excluded(excludes: &ExcludePatterns, path: &str) -> bool {
        excludes.is_excluded(path)
    }

    pub async fn scan(
        folder: &ResolvedStoragePath,
        library_root: &Path,
        recursive: bool,
        include_hidden: bool,
        max_entries: usize,
        archives: &ArchiveWalk,
        excludes: &ExcludePatterns,
    ) -> Result<Self> {
        let span = perf_span!(
            "listing_scan",
            recursive,
            include_hidden,
            max_entries,
            entry_count = Empty,
            conversion_sec = Empty,
            truncated = Empty
        );
        Self::scan_traced(folder, library_root, recursive, include_hidden, max_entries, archives, excludes)
            .instrument(span)
            .await
    }

    async fn scan_traced(
        folder: &ResolvedStoragePath,
        library_root: &Path,
        recursive: bool,
        include_hidden: bool,
        max_entries: usize,
        archives: &ArchiveWalk,
        excludes: &ExcludePatterns,
    ) -> Result<Self> {
        let mut conversion_sec = 0.0;
        let converter = EntryConverter::new(library_root);
        let mut entries = Vec::new();
        let mut folders = vec![WalkFolder {
            folder: folder.clone(),
            found_archive: false,
        }];
        let read_archives = recursive && archives.reads_archives();
        while let Some(WalkFolder { folder, found_archive }) = folders.pop() {
            let mut stream = match folder.find_entries(false, WorkClass::Foreground).await {
                Ok(stream) => stream,
                Err(error) if found_archive => {
                    debug!(path = %folder.path(), ?error, "listing walk: skipped an archive that cannot be read");
                    continue;
                }
                Err(error) => return Err(error),
            };
            while let Some(nested) = stream.next().await {
                let nested = match nested {
                    Ok(nested) => nested,
                    Err(error) if found_archive => {
                        debug!(path = %folder.path(), ?error, "listing walk: stopped reading an archive that failed");
                        break;
                    }
                    Err(error) => return Err(error),
                };
                let conversion_started = Instant::now();
                let entry = converter.convert(&nested)?;
                if (!include_hidden && entry.name.starts_with('.')) || Self::is_excluded(excludes, &entry.path) {
                    conversion_sec += conversion_started.elapsed().as_secs_f64();
                    continue;
                }
                if recursive && matches!(nested.detail, FsEntryDetail::Dir { .. }) {
                    folders.push(WalkFolder {
                        folder: folder.at(nested.path.iter().last().unwrap_or_default())?,
                        found_archive,
                    });
                } else if read_archives && let Some(root) = archives.root_of(&nested).await {
                    folders.push(WalkFolder {
                        folder: root,
                        found_archive: true,
                    });
                }
                entries.push(ListedEntry::new(entry));
                conversion_sec += conversion_started.elapsed().as_secs_f64();
                if recursive && entries.len() >= max_entries {
                    Span::current()
                        .record("entry_count", entries.len())
                        .record("conversion_sec", conversion_sec)
                        .record("truncated", true);
                    return Ok(Self {
                        entries,
                        truncated: true,
                        indexed: false,
                        read_archives,
                    });
                }
            }
        }
        Span::current()
            .record("entry_count", entries.len())
            .record("conversion_sec", conversion_sec)
            .record("truncated", false);
        Ok(Self {
            entries,
            truncated: false,
            indexed: false,
            read_archives,
        })
    }

    /// The Entries that the name index found, with their attributes read from the file system. `read_archives` is whether they include the insides of archives.
    pub fn from_index(entries: Vec<Entry>, truncated: bool, read_archives: bool) -> Self {
        Self {
            entries: entries.into_iter().map(ListedEntry::new).collect(),
            truncated,
            indexed: true,
            read_archives,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn indexed(&self) -> bool {
        self.indexed
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct EntryPosition {
    folder_like: bool,
    key: SortValue,
    path: String,
}

impl EntryPosition {
    fn is_folder_like(entry: &Entry) -> bool {
        entry.is_folder_like()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SortValue {
    Name(String),
    Kind(u8),
    Size(u64),
    ModifiedAt(Option<i64>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ListSortKey {
    Name,
    Kind,
    Size,
    ModifiedAt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ListSort {
    key: ListSortKey,
    descending: bool,
    folders_first: bool,
}

impl ListSort {
    fn parse(sort: Option<&str>, order: Option<&str>, folders_first: bool) -> Result<Self> {
        let key = match sort.unwrap_or("name") {
            "name" => ListSortKey::Name,
            "kind" => ListSortKey::Kind,
            "size" => ListSortKey::Size,
            "modified_at" => ListSortKey::ModifiedAt,
            other => return Err(Error::new(ErrorKind::InvalidInput).with_message(format!("invalid sort: {other}"))),
        };
        let descending = match order.unwrap_or("asc") {
            "asc" => false,
            "desc" => true,
            other => return Err(Error::new(ErrorKind::InvalidInput).with_message(format!("invalid order: {other}"))),
        };
        Ok(Self { key, descending, folders_first })
    }

    fn position(&self, entry: &Entry) -> EntryPosition {
        let key = match self.key {
            ListSortKey::Name => SortValue::Name(entry.name.clone()),
            ListSortKey::Kind => SortValue::Kind(Self::kind_rank(&entry.kind())),
            ListSortKey::Size => SortValue::Size(entry.metadata.size),
            ListSortKey::ModifiedAt => SortValue::ModifiedAt(Self::modified(entry).and_then(|modified| i64::try_from(modified.as_nanosecond()).ok())),
        };
        EntryPosition {
            folder_like: EntryPosition::is_folder_like(entry),
            key,
            path: entry.path.clone(),
        }
    }

    /// フォルダ扱いの Entry を先に置くときは、`order` にかかわらずその組を先にする。
    /// 同じ値の Entry は path で並べ、並びを全順序にする。
    fn compare(&self, a: &EntryPosition, b: &EntryPosition) -> Ordering {
        if self.folders_first {
            let group = b.folder_like.cmp(&a.folder_like);
            if group != Ordering::Equal {
                return group;
            }
        }
        let primary = match (&a.key, &b.key) {
            (SortValue::Name(a), SortValue::Name(b)) => NaturalOrder::compare(a, b),
            (SortValue::Kind(a), SortValue::Kind(b)) => a.cmp(b),
            (SortValue::Size(a), SortValue::Size(b)) => a.cmp(b),
            (SortValue::ModifiedAt(a), SortValue::ModifiedAt(b)) => a.cmp(b),
            // 同じ並べ方のキーだけを比べる。
            _ => Ordering::Equal,
        };
        let ordering = primary.then_with(|| a.path.cmp(&b.path));
        if self.descending { ordering.reverse() } else { ordering }
    }

    fn kind_rank(kind: &EntryType) -> u8 {
        match kind {
            EntryType::Folder => 0,
            EntryType::File => 1,
            EntryType::Link => 2,
        }
    }

    fn modified(entry: &Entry) -> Option<Timestamp> {
        entry.metadata.modified_at
    }
}

impl ListSort {
    pub fn indices(&self, entries: &ListingEntries) -> Vec<usize> {
        let _span = perf_span!("listing_sort", entry_count = entries.len()).entered();
        let positions: Vec<_> = entries.entries.iter().map(|entry| self.position(&entry.entry)).collect();
        let mut indices: Vec<_> = (0..positions.len()).collect();
        indices.sort_by(|&a, &b| self.compare(&positions[a], &positions[b]));
        indices
    }
}

#[cfg(test)]
mod tests {
    use omnius_core_base::{clock::ClockUtc, tsid::TsidProviderImpl};
    use rand::{SeedableRng as _, rngs::ChaCha20Rng};
    use testresult::TestResult;

    use super::{test_support::*, *};
    use crate::service::{ArchiveOptions, ArchiveRuntime, LocalStorageDriver, StorageService, WorkBudget};

    const RECURSIVE: Conditions<'static> = Conditions {
        recursive: true,
        inside_archives: false,
        include_hidden: false,
        folders_first: false,
        query: None,
        rating: None,
        tags: &[],
        kinds: &[],
        sort: None,
        order: None,
        offset: 0,
        limit: None,
    };

    /// The names of `entries` that `conditions` keep, in their order.
    fn names(conditions: Conditions, entries: &ListingEntries) -> Vec<String> {
        let options = conditions.options();
        let indices = options.sort().indices(entries);
        options
            .matching(entries, &indices)
            .into_iter()
            .map(|index| entries.entries[index].entry.name.clone())
            .collect()
    }

    fn mixed(read_archives: bool) -> ListingEntries {
        ListingEntries {
            read_archives,
            ..walked(vec![folder("dir"), file("pack.zip", true), entry("notes.txt"), entry("a.png"), entry("clip.mp4")])
        }
    }

    #[test]
    fn a_recursive_listing_returns_no_folder_and_no_archive_it_read() {
        for inside_archives in [false, true] {
            let conditions = Conditions { inside_archives, ..RECURSIVE };
            assert_eq!(names(conditions, &mixed(true)), ["a.png", "clip.mp4", "notes.txt"]);
        }
        assert_eq!(
            names(RECURSIVE, &mixed(false)),
            ["a.png", "clip.mp4", "notes.txt", "pack.zip"],
            "an archive that was not read is a file"
        );
    }

    #[test]
    fn named_kinds_return_exactly_those_kinds() {
        let cases: [(&[&str], &[&str]); 5] = [
            (&["folder"], &["dir"]),
            (&["archive"], &["pack.zip"]),
            (&["image", "video"], &["a.png", "clip.mp4"]),
            (&["other"], &["notes.txt"]),
            (&["other", "folder"], &["dir", "notes.txt"]),
        ];
        for (kinds, expected) in cases {
            for read_archives in [false, true] {
                for recursive in [false, true] {
                    let conditions = Conditions { kinds, recursive, ..RECURSIVE };
                    assert_eq!(names(conditions, &mixed(read_archives)), expected, "{kinds:?} {read_archives} {recursive}");
                }
            }
        }
    }

    #[test]
    fn a_listing_of_direct_children_returns_every_kind() {
        for inside_archives in [false, true] {
            for read_archives in [false, true] {
                let conditions = Conditions {
                    inside_archives,
                    ..Default::default()
                };
                assert_eq!(names(conditions, &mixed(read_archives)), ["a.png", "clip.mp4", "dir", "notes.txt", "pack.zip"]);
            }
        }
    }

    #[test]
    fn the_index_answers_a_recursive_listing_with_a_condition_or_the_insides() {
        let conditions = |conditions: Conditions| conditions.options().index_conditions();
        let named = Conditions { query: Some("pic"), ..RECURSIVE };
        let inside = Conditions {
            inside_archives: true,
            ..RECURSIVE
        };
        assert!(conditions(RECURSIVE).is_none());
        assert!(conditions(inside).is_some_and(|found| found.inside_archives() && found.terms().is_empty()));
        assert!(conditions(named).is_some_and(|found| !found.inside_archives()));
        for listing in [named, inside] {
            assert!(conditions(Conditions { recursive: false, ..listing }).is_none(), "direct children");
            assert!(conditions(Conditions { include_hidden: true, ..listing }).is_none(), "hidden Entries");
        }
    }

    #[test]
    fn index_conditions_differ_by_the_kinds_and_the_insides() {
        let conditions = |query, kinds, inside_archives| {
            let conditions = Conditions {
                query,
                kinds,
                inside_archives,
                ..RECURSIVE
            };
            conditions.options().index_conditions().unwrap()
        };
        let key = |query, kinds, inside_archives| conditions(query, kinds, inside_archives).key();
        assert_eq!(key(None, &[], true), key(None, &[], true));
        assert_ne!(key(None, &[], true), key(None, &["image"], true));
        assert_ne!(key(None, &["image"], true), key(None, &["image", "video"], true));
        assert_eq!(key(None, &["image"], true), key(None, &["image"], true));
        assert_ne!(key(Some("pic"), &[], false), key(Some("pic"), &[], true));
        // Without the insides the default kinds keep archives, and with them they do not, so the two answers differ in their kinds too.
        let default_kinds = |inside_archives| conditions(Some("pic"), &[], inside_archives).kinds;
        assert!(default_kinds(false).contains(EntryKind::Archive));
        assert!(!default_kinds(true).contains(EntryKind::Archive));
        assert!(!default_kinds(false).contains(EntryKind::Folder));
    }

    #[test]
    fn sorts_names_in_natural_order() {
        let entries = walked(["10.jpg", "2.jpg", "1.jpg", "B.jpg", "a.jpg"].map(entry).to_vec());
        assert_eq!(names(Conditions::default(), &entries), ["1.jpg", "2.jpg", "10.jpg", "a.jpg", "B.jpg"]);
        let descending = Conditions {
            order: Some("desc"),
            ..Default::default()
        };
        assert_eq!(names(descending, &entries), ["B.jpg", "a.jpg", "10.jpg", "2.jpg", "1.jpg"]);
    }

    #[test]
    fn folders_and_archives_come_first_in_both_orders() {
        let entries = walked(vec![entry("b.txt"), folder("z"), file("a.zip", true), entry("a.txt"), folder("c")]);
        let ascending = Conditions {
            folders_first: true,
            ..Default::default()
        };
        assert_eq!(names(ascending, &entries), ["a.zip", "c", "z", "a.txt", "b.txt"]);
        let descending = Conditions { order: Some("desc"), ..ascending };
        assert_eq!(names(descending, &entries), ["z", "c", "a.zip", "b.txt", "a.txt"]);
    }

    #[test]
    fn a_name_condition_matches_normalized_names() {
        let entries = walked(["か\u{3099}abc.JPG", "other.jpg", "がABC.txt"].map(entry).to_vec());
        let named = |query| {
            names(
                Conditions {
                    query: Some(query),
                    ..Default::default()
                },
                &entries,
            )
        };
        assert_eq!(named(" がＡＢＣ  jpg "), ["か\u{3099}abc.JPG"]);
        assert_eq!(named("　 ").len(), 3, "a query of spaces is no condition");
    }

    #[test]
    fn rejects_a_limit_out_of_range() {
        for limit in [0, MAX_LIST_LIMIT + 1] {
            let request = Conditions {
                limit: Some(limit),
                ..Default::default()
            }
            .request();
            assert_eq!(*ListOptions::from_entries(&request).unwrap_err().kind(), ErrorKind::InvalidInput);
        }
    }

    #[test]
    fn from_entries_refuses_what_a_listing_does_not_take() {
        let base = |timeline: bool| {
            let mut request = Conditions::default().request();
            request.options = None;
            request.sort = timeline.then(|| "timeline_date".to_string());
            request.page = Some(PageRequest::new(if timeline { PageKind::Cursor } else { PageKind::Offset }));
            request
        };
        let text = |value: &str| Some(value.to_string());
        let option = |folders_first: Option<bool>, include_hidden: Option<bool>| {
            Some(ListRequestOptions {
                folders_first,
                include_hidden,
                fields: None,
            })
        };
        let filter = |request: &mut ListRequest, rating: Option<&str>, kind: Option<&str>| {
            let filter = request.filter.as_mut().unwrap();
            filter.rating = rating.map(str::to_string);
            filter.kinds = kind.map(|kind| vec![kind.to_string()]);
        };
        type Change<'a> = &'a dyn Fn(&mut ListRequest);
        let refused: [(&str, bool, Change); 14] = [
            ("an unknown sort", false, &|request| request.sort = text("bogus")),
            ("the name of the Layout as a sort", false, &|request| request.sort = text("timeline")),
            ("an unknown order", false, &|request| request.order = text("sideways")),
            ("an unknown kind", false, &|request| filter(request, None, Some("bogus"))),
            ("a kind in another case", false, &|request| filter(request, None, Some("Image"))),
            ("an unknown rating", false, &|request| filter(request, Some("great"), None)),
            ("a cursor page in another order", false, &|request| request.page = Some(PageRequest::new(PageKind::Cursor))),
            ("an ascending timeline", true, &|request| request.order = text("asc")),
            ("folders first in a timeline", true, &|request| request.options = option(Some(true), None)),
            ("folders not first in a timeline", true, &|request| request.options = option(Some(false), None)),
            ("hidden Entries in a timeline", true, &|request| request.options = option(None, Some(true))),
            ("an offset page in a timeline", true, &|request| request.page = Some(PageRequest::new(PageKind::Offset))),
            ("an offset of zero in a timeline", true, &|request| request.page.as_mut().unwrap().offset = Some(0)),
            ("an offset in a timeline", true, &|request| request.page.as_mut().unwrap().offset = Some(5)),
        ];
        for (case, timeline, change) in refused {
            assert!(ListOptions::from_entries(&base(timeline)).is_ok(), "{case}");
            let mut request = base(timeline);
            change(&mut request);
            let error = ListOptions::from_entries(&request).map(|_| ()).unwrap_err();
            assert_eq!(*error.kind(), ErrorKind::InvalidInput, "{case}");
        }
        let mut descending = base(true);
        descending.order = text("desc");
        assert!(ListOptions::from_entries(&descending).is_ok());
    }

    async fn storage(root: &Path, options: ArchiveOptions) -> Result<Arc<StorageService>> {
        let provider = Arc::new(Mutex::new(TsidProviderImpl::new(ClockUtc, ChaCha20Rng::seed_from_u64(1), 16)));
        let budget = Arc::new(WorkBudget::default());
        let runtime = Arc::new(ArchiveRuntime::open(options, &root.join("cache"), budget.clone()).await?);
        Ok(Arc::new(StorageService::new(Arc::new(LocalStorageDriver::new(provider, budget)), runtime)))
    }

    /// Walks the archive `pack.7z` of `root/library` as an archive location is walked, and returns every path it lists and whether it read archives like folders.
    async fn walk_archive_location(root: &Path, max_nested_depth: usize, descend: bool) -> Result<(Vec<String>, bool)> {
        let options = ArchiveOptions {
            max_nested_depth,
            ..ArchiveOptions::default()
        };
        let storage = storage(root, options).await?;
        let library_root = root.join("library");
        let mut nested = crate::model::NestedPathBuf::try_from(library_root.join("pack.7z").as_path()).map_err(|error| Error::from_error(error, ErrorKind::InvalidInput))?;
        nested.push_archive_root().map_err(|error| Error::from_error(error, ErrorKind::InvalidInput))?;
        let folder = storage.resolve_entry(&nested, WorkClass::Foreground).await?;
        let walk = if descend {
            ArchiveWalk::Descend { storage, max_nested_depth }
        } else {
            ArchiveWalk::Skip
        };
        let scanned = ListingEntries::scan(&folder, &library_root, true, false, 1000, &walk, &ExcludePatterns::default()).await?;
        let mut paths = scanned.entries.iter().map(|listed| listed.entry.path.clone()).collect::<Vec<_>>();
        paths.sort();
        Ok((paths, scanned.read_archives))
    }
    #[tokio::test]
    async fn a_walk_of_an_archive_location_lists_a_nested_archive_as_one_entry_without_the_insides() -> TestResult {
        let dir = tempfile::tempdir()?;
        std::fs::create_dir(dir.path().join("library"))?;
        write_nested_archives(&dir.path().join("library"))?;
        let (paths, read_archives) = walk_archive_location(dir.path(), 4, false).await?;
        assert_eq!(paths, ["/pack.7z/a.txt", "/pack.7z/dir", "/pack.7z/dir/b.png", "/pack.7z/nested.7z"]);
        assert!(!read_archives);
        Ok(())
    }
    #[tokio::test]
    async fn a_walk_of_an_archive_location_reads_nested_archives_with_the_insides() -> TestResult {
        let dir = tempfile::tempdir()?;
        std::fs::create_dir(dir.path().join("library"))?;
        write_nested_archives(&dir.path().join("library"))?;
        let (paths, read_archives) = walk_archive_location(dir.path(), 4, true).await?;
        assert_eq!(
            paths,
            [
                "/pack.7z/a.txt",
                "/pack.7z/dir",
                "/pack.7z/dir/b.png",
                "/pack.7z/nested.7z",
                "/pack.7z/nested.7z/c.png",
                "/pack.7z/nested.7z/deeper.7z",
                "/pack.7z/nested.7z/deeper.7z/d.txt"
            ]
        );
        assert!(read_archives, "archives are read like folders, so they are not returned as Entries of their own");
        Ok(())
    }
    #[tokio::test]
    async fn a_walk_that_reads_nested_archives_stops_at_the_depth_limit() -> TestResult {
        let dir = tempfile::tempdir()?;
        std::fs::create_dir(dir.path().join("library"))?;
        write_nested_archives(&dir.path().join("library"))?;
        // `pack.7z` is the first archive file and `nested.7z` the second, so `deeper.7z` would be the third.
        let (paths, _) = walk_archive_location(dir.path(), 2, true).await?;
        assert!(paths.contains(&"/pack.7z/nested.7z/c.png".to_string()));
        assert!(paths.contains(&"/pack.7z/nested.7z/deeper.7z".to_string()), "the archive at the limit is an Entry");
        assert!(!paths.contains(&"/pack.7z/nested.7z/deeper.7z/d.txt".to_string()), "and is not read: {paths:?}");
        let (paths, _) = walk_archive_location(dir.path(), 1, true).await?;
        assert!(paths.contains(&"/pack.7z/nested.7z".to_string()));
        assert!(!paths.contains(&"/pack.7z/nested.7z/c.png".to_string()), "{paths:?}");
        Ok(())
    }
    async fn listed_paths(state: &crate::service::Engine, path: &str, inside_archives: bool) -> Result<Vec<String>> {
        let scope = scope(&[&format!("test{path}")], true, inside_archives);
        let options = Conditions { inside_archives, ..RECURSIVE }.options();
        let listing = state.library.list_entries(&scope, &Default::default(), &options).await?;
        let mut paths = listing.entries.into_iter().map(|scoped| scoped.entry.path).collect::<Vec<_>>();
        paths.sort();
        Ok(paths)
    }

    #[tokio::test]
    async fn a_walk_under_a_local_folder_reads_no_archive_and_an_archive_location_reads_its_insides() -> TestResult {
        let (_dir, state) = crate::service::library::mutation::tests::state().await?;
        let library = &state.conf.libraries[0].path;
        write_nested_archives(library)?;
        std::fs::write(library.join("top.txt"), b"t")?;

        // The index is not usable, so a walk answers, and it reads no archive whatever the Scope reads. An archive is a file to it.
        for inside_archives in [false, true] {
            assert_eq!(listed_paths(&state, "/", inside_archives).await?, ["/pack.7z", "/top.txt"], "insides {inside_archives}");
        }
        // An archive location is always walked inside, and reads the archives nested in it only with the insides.
        assert_eq!(
            listed_paths(&state, "/pack.7z", false).await?,
            ["/pack.7z/a.txt", "/pack.7z/dir/b.png", "/pack.7z/nested.7z"]
        );
        assert_eq!(
            listed_paths(&state, "/pack.7z", true).await?,
            ["/pack.7z/a.txt", "/pack.7z/dir/b.png", "/pack.7z/nested.7z/c.png", "/pack.7z/nested.7z/deeper.7z/d.txt"],
            "an archive read like a folder is not an Entry of its own"
        );
        Ok(())
    }
    /// Walks `root/library`, and returns every path it lists in order and whether it was cut off.
    async fn walk_library(root: &Path, include_hidden: bool, limit: usize) -> Result<(Vec<String>, bool)> {
        let library_root = root.join("library");
        let nested = crate::model::NestedPathBuf::try_from(library_root.as_path()).map_err(|error| Error::from_error(error, ErrorKind::InvalidInput))?;
        let folder = storage(root, ArchiveOptions::default()).await?.resolve_entry(&nested, WorkClass::Foreground).await?;
        let scanned = ListingEntries::scan(&folder, &library_root, true, include_hidden, limit, &ArchiveWalk::Skip, &ExcludePatterns::default()).await?;
        let mut paths = scanned.entries.iter().map(|listed| listed.entry.path.clone()).collect::<Vec<_>>();
        paths.sort();
        Ok((paths, scanned.truncated))
    }

    #[tokio::test]
    async fn a_recursive_walk_stops_at_the_limit() -> TestResult {
        let dir = tempfile::tempdir()?;
        std::fs::create_dir(dir.path().join("library"))?;
        for n in 0..5 {
            std::fs::write(dir.path().join(format!("library/{n}.txt")), b"x")?;
        }
        let (paths, truncated) = walk_library(dir.path(), false, 3).await?;
        assert_eq!((paths.len(), truncated), (3, true));
        Ok(())
    }

    #[tokio::test]
    async fn a_recursive_walk_skips_hidden_folders_and_files() -> TestResult {
        let dir = tempfile::tempdir()?;
        std::fs::create_dir_all(dir.path().join("library/.hidden/deep"))?;
        std::fs::create_dir_all(dir.path().join("library/visible"))?;
        std::fs::write(dir.path().join("library/.hidden/deep/secret.txt"), b"secret")?;
        std::fs::write(dir.path().join("library/visible/show.txt"), b"show")?;
        std::fs::write(dir.path().join("library/visible/.secret.txt"), b"secret")?;
        assert_eq!(walk_library(dir.path(), false, 100).await?.0, ["/visible", "/visible/show.txt"]);
        assert_eq!(walk_library(dir.path(), true, 100).await?.0.len(), 6);
        Ok(())
    }
}
