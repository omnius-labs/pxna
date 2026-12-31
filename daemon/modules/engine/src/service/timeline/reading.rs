use std::collections::HashMap;

use crate::{
    prelude::*,
    service::{listing::ExcludePatterns, path_range::PathRange},
};

use super::TimelineKind;

/// One location of a reading: a Library with its root or a path in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineLocation {
    library: String,
    /// The Library-relative path with its leading `/` and without a trailing one, or `/` for the root.
    path: String,
    /// Whether the location is an archive or a path inside one, which reads every row under it.
    in_archive: bool,
}

impl TimelineLocation {
    pub fn new(library: &str, path: &str, in_archive: bool) -> Self {
        let trimmed = path.trim_matches('/');
        Self {
            library: library.to_string(),
            path: if trimmed.is_empty() { "/".to_string() } else { format!("/{trimmed}") },
            in_archive,
        }
    }

    fn is_root(&self) -> bool {
        self.path == "/"
    }

    /// Whether this location is an archive or inside one and `other` is in the same Library at or under its path, so that reading this location with the descendants
    /// reads every row of `other` too.
    pub fn reads_every_row_under(&self, other: &Self) -> bool {
        self.in_archive && self.library == other.library && (other.path == self.path || other.path.starts_with(&format!("{}/", self.path)))
    }
}

/// What a reading of the index keeps from the locations' rows: the Scope's locations and choices, and the kinds of the Filter.
///
/// A location that is the root of a Library reads the Library's rows, and any other location the rows under its path. Locations are not expected to
/// overlap, since the caller drops the locations that another location covers; a location given twice is read once.
#[derive(Debug, Clone)]
pub struct TimelineReading {
    locations: Vec<TimelineLocation>,
    /// Whether the descendants of the locations are read, and not only their direct children.
    recursive: bool,
    /// Whether the archives found under the locations are read. A location that is in an archive reads that archive's inside regardless.
    inside_archives: bool,
    /// The kinds to keep. None given keeps both images and videos.
    kinds: Vec<TimelineKind>,
    /// The exclusion patterns that apply to each Library, whose matches and the rows under an excluded folder are left out.
    excludes: HashMap<String, ExcludePatterns>,
}

impl TimelineReading {
    pub fn new(locations: Vec<TimelineLocation>, recursive: bool, inside_archives: bool, kinds: Vec<TimelineKind>) -> Self {
        Self {
            locations,
            recursive,
            inside_archives,
            kinds,
            excludes: HashMap::new(),
        }
    }

    /// The reading that leaves out the rows matched by `excludes` and the rows under a folder they exclude. Their per-month counts are counted from the rows,
    /// since no count per Library can leave them out.
    pub fn with_excludes(mut self, excludes: HashMap<String, ExcludePatterns>) -> Self {
        self.excludes = excludes;
        self
    }

    /// The Libraries of the locations, which may repeat.
    pub fn libraries(&self) -> impl Iterator<Item = &str> {
        self.locations.iter().map(|location| location.library.as_str())
    }

    /// Whether every location is the root of a Library, the descendants are read, and no pattern is excluded, so that the counts held per Library can answer.
    pub(super) fn is_whole_libraries(&self) -> bool {
        self.recursive && self.excludes.values().all(ExcludePatterns::is_empty) && self.locations.iter().all(TimelineLocation::is_root)
    }

    /// The queries that read this: the Library roots together, which the date order serves, and every other location by its path.
    ///
    /// A location that is a root reads by the date order only when the descendants are read, since direct children are found by the path.
    pub(super) fn sources(&self) -> Result<Vec<TimelineSource>> {
        if self.locations.is_empty() {
            return Err(Error::new(ErrorKind::InvalidInput).with_public_message("at least one location is needed"));
        }
        let mut roots = Vec::<String>::new();
        let mut paths = Vec::<&TimelineLocation>::new();
        for location in &self.locations {
            if location.is_root() && self.recursive {
                if !roots.contains(&location.library) {
                    roots.push(location.library.clone());
                }
            } else if !paths.contains(&location) {
                paths.push(location);
            }
        }
        let mut sources = Vec::new();
        if !roots.is_empty() {
            sources.push(TimelineSource::new(roots, None, self, false));
        }
        for location in paths {
            sources.push(TimelineSource::new(vec![location.library.clone()], Some(&location.path), self, location.in_archive));
        }
        Ok(sources)
    }
}

/// One query's worth of a reading: the Libraries it reads, the range of paths under a location, and the conditions on the rows.
pub(super) struct TimelineSource {
    pub libraries: Vec<String>,
    /// The location whose descendants are read. The location itself is not among them.
    pub range: PathRange,
    /// With direct children only, the position in a path, counting from 1, where the part after the location's path begins.
    pub direct_from: Option<i64>,
    /// Whether only rows whose path is their local file's are read, which leaves out the insides of archives.
    pub outside_only: bool,
    /// The one kind that is read, or none for both.
    pub kind: Option<TimelineKind>,
    /// The exclusion patterns of the Libraries this source reads.
    excludes: HashMap<String, ExcludePatterns>,
}

impl TimelineSource {
    fn new(libraries: Vec<String>, path: Option<&str>, reading: &TimelineReading, in_archive: bool) -> Self {
        let range = PathRange::of(path.unwrap_or("/"));
        let mut kinds = reading.kinds.clone();
        kinds.dedup();
        let excludes = reading
            .excludes
            .iter()
            .filter(|(library, _)| libraries.contains(library))
            .map(|(library, patterns)| (library.clone(), patterns.clone()))
            .collect();
        Self {
            libraries,
            direct_from: (!reading.recursive).then(|| range.path().map_or(2, |path| path.chars().count() as i64 + 2)),
            range,
            // A location in an archive reads every row under it, whether or not the Scope reads the insides of archives.
            outside_only: !reading.inside_archives && !in_archive,
            kind: match kinds.as_slice() {
                [kind] => Some(*kind),
                _ => None,
            },
            excludes,
        }
    }

    pub fn has_excludes(&self) -> bool {
        self.excludes.values().any(|patterns| !patterns.is_empty())
    }

    /// Whether the row at `path` of `library` is left out by the patterns of its Library.
    pub fn is_excluded(&self, library: &str, path: &str) -> bool {
        self.excludes.get(library).is_some_and(|patterns| patterns.is_excluded(path))
    }
}
