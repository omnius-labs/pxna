use std::path::Path;

use omnius_pxna_engine::service::{NestedFsEntry, ResolvedStoragePath};
use omnius_pxna_interface::models;

use crate::{config::LibraryConfig, prelude::*, service::library::LibraryRelativePath};

/// How many locations a Scope has at most.
pub const MAX_LOCATIONS: usize = 64;

/// How many excluded places a Scope has at most.
pub const MAX_EXCLUDES: usize = 64;

/// One location of a Scope: a Library and a Library-relative path, as the client named it.
///
/// The path is kept as it was given, because the response names the locations that were cut off, walked, or missing by it.
/// Two locations are equal when their Library ids and the paths as given are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeLocation {
    library_id: String,
    given_path: String,
    path: LibraryRelativePath,
}

impl ScopeLocation {
    /// A Library id that is not of the form a configured one has and a path that is not a Library-relative path are `InvalidInput`.
    /// Whether the Library is configured is not checked: a location in a Library that is not is a missing location.
    pub fn new(library_id: &str, path: &str) -> Result<Self> {
        if !LibraryConfig::is_valid_id(library_id) {
            return Err(Error::new(ErrorKind::InvalidInput).with_message(format!("location has no valid library id: {library_id:?}")));
        }
        Ok(Self {
            library_id: library_id.to_string(),
            given_path: path.to_string(),
            path: LibraryRelativePath::parse(path)?,
        })
    }

    /// The location a request names: its Library id and its path as sent.
    pub fn from_request(location: &models::LibraryPath) -> Result<Self> {
        Self::new(&location.library_id, &location.path)
    }

    /// The Library id and the path as they were given, which a response names the location by.
    pub fn to_response(&self) -> models::LibraryPath {
        models::LibraryPath::new(self.library_id.clone(), self.given_path.clone())
    }

    pub fn library_id(&self) -> &str {
        &self.library_id
    }

    /// The path as it was given.
    pub fn given_path(&self) -> &str {
        &self.given_path
    }

    pub fn path(&self) -> &LibraryRelativePath {
        &self.path
    }
}

/// The locations of a listing, the excluded places under which nothing is read, and whether it reads the descendants of the locations and the insides of archives.
#[derive(Debug, Clone)]
pub struct Scope {
    locations: Vec<ScopeLocation>,
    /// In the same form as the locations. Whether one names anything is not checked.
    excludes: Vec<ScopeLocation>,
    recursive: bool,
    inside_archives: bool,
}

impl Scope {
    /// None and more than `MAX_LOCATIONS` locations are `InvalidInput`.
    pub fn new(locations: Vec<ScopeLocation>, recursive: bool, inside_archives: bool) -> Result<Self> {
        if locations.is_empty() || locations.len() > MAX_LOCATIONS {
            return Err(Error::new(ErrorKind::InvalidInput).with_message(format!("a scope has 1-{MAX_LOCATIONS} locations: {}", locations.len())));
        }
        Ok(Self {
            locations,
            excludes: Vec::new(),
            recursive,
            inside_archives,
        })
    }

    /// The Scope with these excluded places. More than `MAX_EXCLUDES` are `InvalidInput`.
    pub fn with_excludes(mut self, excludes: Vec<ScopeLocation>) -> Result<Self> {
        if excludes.len() > MAX_EXCLUDES {
            return Err(Error::new(ErrorKind::InvalidInput).with_message(format!("a scope has at most {MAX_EXCLUDES} excluded places: {}", excludes.len())));
        }
        self.excludes = excludes;
        Ok(self)
    }

    /// The Scope a request names: its locations, in the order sent, its excluded places, and its choices.
    pub fn from_request(scope: &models::EntryScope) -> Result<Self> {
        Self::new(
            scope.locations.iter().map(ScopeLocation::from_request).collect::<Result<_>>()?,
            scope.recursive.unwrap_or(false),
            scope.inside_archives.unwrap_or(false),
        )?
        .with_excludes(
            scope
                .excludes
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(ScopeLocation::from_request)
                .collect::<Result<_>>()?,
        )
    }

    pub fn locations(&self) -> &[ScopeLocation] {
        &self.locations
    }

    pub fn excludes(&self) -> &[ScopeLocation] {
        &self.excludes
    }

    /// Whether the place at `segments` of `library_id` is an excluded place or under one, so that it adds nothing.
    pub fn is_excluded(&self, library_id: &str, segments: &[String]) -> bool {
        self.excludes
            .iter()
            .any(|exclude| exclude.library_id() == library_id && segments.starts_with(exclude.path().segments()))
    }

    /// The excluded places strictly under the folder at `segments` of `library_id`, as Library-relative paths in normal form: the ones a listing of that location leaves out.
    pub fn excludes_under(&self, library_id: &str, segments: &[String]) -> Vec<String> {
        let mut paths = self
            .excludes
            .iter()
            .filter(|exclude| exclude.library_id() == library_id && exclude.path().segments().len() > segments.len() && exclude.path().segments().starts_with(segments))
            .map(|exclude| exclude.path().absolute())
            .collect::<Vec<_>>();
        paths.sort();
        paths.dedup();
        paths
    }

    pub fn recursive(&self) -> bool {
        self.recursive
    }

    pub fn inside_archives(&self) -> bool {
        self.inside_archives
    }
}

/// Test helpers: the tests name a location by the compact text `library/path`, which is the Library id and the path as given, the path with its leading `/` or none.
#[cfg(test)]
impl ScopeLocation {
    /// Splits `value` at its first `/` into the Library id and the path, which is empty when there is none.
    pub fn parse(value: &str) -> Result<Self> {
        let (library_id, path) = value.find('/').map_or((value, ""), |index| value.split_at(index));
        Self::new(library_id, path)
    }

    /// The text `parse` was given, which `parse` reads back as this location.
    pub fn value(&self) -> String {
        format!("{}{}", self.library_id, self.given_path)
    }
}

#[cfg(test)]
impl Scope {
    /// A Scope of the locations named by `ScopeLocation::parse`.
    pub fn parse(values: &[String], recursive: bool, inside_archives: bool) -> Result<Self> {
        Self::new(values.iter().map(|value| ScopeLocation::parse(value)).collect::<Result<_>>()?, recursive, inside_archives)
    }
}

/// Where a resolved location is: its Library, its Library-relative path, and the archive files on the way to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocationPlace {
    library_id: String,
    segments: Vec<String>,
    /// The Library-relative path of each archive file on the location's path, outermost first, the location itself included when it is an archive.
    archive_files: Vec<Vec<String>>,
}

impl LocationPlace {
    pub fn new(library_id: &str, segments: &[String], archive_files: Vec<Vec<String>>) -> Self {
        Self {
            library_id: library_id.to_string(),
            segments: segments.to_vec(),
            archive_files,
        }
    }

    /// The archive files on a resolved path are the archive segments of its `NestedPath`: every segment but the last, each the path of an archive file
    /// inside the one before it, and the first a host path under the Library root.
    fn of_resolved(location: &ScopeLocation, folder: &ResolvedStoragePath, library_root: &Path) -> Result<Self> {
        let segments = folder.path().iter().collect::<Vec<_>>();
        let mut archive_files = Vec::new();
        let mut current = Vec::<String>::new();
        for (index, segment) in segments.iter().take(segments.len().saturating_sub(1)).enumerate() {
            if index == 0 {
                let relative = Path::new(segment)
                    .strip_prefix(library_root)
                    .map_err(|_| Error::new(ErrorKind::UnexpectedError).with_message(format!("entry is outside of the library: {segment}")))?;
                current = relative.iter().map(|part| part.to_string_lossy().into_owned()).collect();
            } else {
                current.extend(segment.split('/').filter(|part| !part.is_empty()).map(str::to_string));
            }
            archive_files.push(current.clone());
        }
        Ok(Self::new(location.library_id(), location.path().segments(), archive_files))
    }

    /// Whether the Entries of this location are the Entries of `lower` too, so that `lower` adds nothing to a listing that has this location.
    ///
    /// A location covers itself, and a recursive one covers every location of its Library whose path is at or under its own, unless an archive boundary lies between them
    /// and the Scope does not read the insides of archives, since the upper location then lists that archive as one Entry. An archive boundary lies between a location
    /// and one under it when an archive file on the lower location's path, the lower location itself when it is an archive, is strictly under the upper location's path.
    pub fn covers(&self, lower: &Self, scope: &Scope) -> bool {
        if self.library_id != lower.library_id || !lower.segments.starts_with(&self.segments) {
            return false;
        }
        if self.segments == lower.segments {
            return true;
        }
        if !scope.recursive() {
            return false;
        }
        scope.inside_archives() || !lower.archive_files.iter().any(|file| file.len() > self.segments.len() && file.starts_with(&self.segments))
    }
}

/// A location that exists, with what the listing of it is built from.
pub struct ResolvedLocation {
    location: ScopeLocation,
    /// The excluded places under the location, which its listing leaves out.
    excludes: Vec<String>,
    place: LocationPlace,
    folder: ResolvedStoragePath,
    entry: NestedFsEntry,
}

impl ResolvedLocation {
    pub fn new(location: ScopeLocation, excludes: Vec<String>, folder: ResolvedStoragePath, entry: NestedFsEntry, library_root: &Path) -> Result<Self> {
        Ok(Self {
            place: LocationPlace::of_resolved(&location, &folder, library_root)?,
            location,
            excludes,
            folder,
            entry,
        })
    }

    pub fn location(&self) -> &ScopeLocation {
        &self.location
    }

    pub fn place(&self) -> &LocationPlace {
        &self.place
    }

    /// The excluded places under the location, as Library-relative paths in normal form.
    pub fn excludes(&self) -> &[String] {
        &self.excludes
    }

    pub fn folder(&self) -> &ResolvedStoragePath {
        &self.folder
    }

    pub fn entry(&self) -> &NestedFsEntry {
        &self.entry
    }
}

/// What resolving one location came to.
pub enum LocationResolution {
    Found(Box<ResolvedLocation>),
    /// The location's folder or Library does not exist, or it names a file that is neither a folder nor an archive.
    Missing(ScopeLocation),
}

/// The locations of a Scope that exist and add Entries, in the order they were given, and the locations that are missing.
pub struct ResolvedScope {
    locations: Vec<ResolvedLocation>,
    missing: Vec<ScopeLocation>,
}

impl ResolvedScope {
    /// Drops, among the resolved locations only, each location that another one covers, keeping the covering location at its own position and, of two identical locations, the first.
    /// A missing location covers nothing, and is named whatever covers its path.
    pub fn new(resolutions: Vec<LocationResolution>, scope: &Scope) -> Self {
        let mut found = Vec::new();
        let mut missing = Vec::<ScopeLocation>::new();
        for resolution in resolutions {
            match resolution {
                LocationResolution::Found(location) => found.push(*location),
                LocationResolution::Missing(location) if !missing.contains(&location) => missing.push(location),
                LocationResolution::Missing(_) => {}
            }
        }
        let places = found.iter().map(|location| location.place().clone()).collect::<Vec<_>>();
        let kept = (0..places.len())
            .map(|index| {
                !places
                    .iter()
                    .enumerate()
                    .any(|(other, place)| other != index && place.covers(&places[index], scope) && (other < index || !places[index].covers(place, scope)))
            })
            .collect::<Vec<_>>();
        let locations = found.into_iter().zip(kept).filter_map(|(location, kept)| kept.then_some(location)).collect();
        Self { locations, missing }
    }

    pub fn locations(&self) -> &[ResolvedLocation] {
        &self.locations
    }

    /// The missing locations as they were given, in the order they were given, one of identical locations.
    pub fn missing(&self) -> &[ScopeLocation] {
        &self.missing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(value: &str) -> Result<ScopeLocation> {
        ScopeLocation::parse(value)
    }

    fn scope(recursive: bool, inside_archives: bool) -> Scope {
        Scope {
            locations: Vec::new(),
            excludes: Vec::new(),
            recursive,
            inside_archives,
        }
    }

    fn segments(path: &str) -> Vec<String> {
        path.split('/').filter(|part| !part.is_empty()).map(str::to_string).collect()
    }

    /// The place of a location at `path` of `library`, with the Library-relative paths of the archive files on its way.
    fn place(library: &str, path: &str, archive_files: &[&str]) -> LocationPlace {
        LocationPlace::new(library, &segments(path), archive_files.iter().map(|file| segments(file)).collect())
    }

    #[test]
    fn a_location_value_is_a_library_id_and_a_path_test() -> testresult::TestResult {
        let location = parse("photos/2025/trip")?;
        assert_eq!(
            (location.library_id(), location.path().segments(), location.value().as_str()),
            ("photos", &["2025".to_string(), "trip".to_string()][..], "photos/2025/trip")
        );
        let root = parse("photos")?;
        assert_eq!((root.library_id(), root.path().segments().len()), ("photos", 0));
        // The trailing slash and `.` are not significant, `..` cancels a segment, and the value is kept as it was given.
        let unclean = parse("photos/a/../b/./")?;
        assert_eq!(unclean.path().segments(), ["b".to_string()]);
        assert_eq!(unclean.value(), "photos/a/../b/./");
        assert_eq!(parse("photos/")?.path().segments().len(), 0);
        // A path inside an archive is an ordinary path to the parser.
        assert_eq!(parse("photos/pack.7z/dir")?.path().segments(), ["pack.7z".to_string(), "dir".to_string()]);
        Ok(())
    }

    #[test]
    fn a_malformed_location_value_is_invalid_input_test() {
        for value in ["", "/photos", "/", "photos/../..", "photos/a\\b", "photos/C:/x", "photos/a\0b"] {
            assert_eq!(*parse(value).unwrap_err().kind(), ErrorKind::InvalidInput, "{value:?}");
        }
    }

    #[test]
    fn a_location_is_built_from_a_library_id_and_a_path_kept_as_given_test() -> testresult::TestResult {
        let location = ScopeLocation::new("photos", "/a/../b/./")?;
        assert_eq!(
            (location.library_id(), location.given_path(), location.path().segments()),
            ("photos", "/a/../b/./", ["b".to_string()].as_slice())
        );
        assert_eq!(location.value(), "photos/a/../b/./");
        // A path with or without its leading `/`, and the root as `/` or as nothing, are the same place and different locations as given.
        assert_eq!(ScopeLocation::new("photos", "/")?.path().segments(), ScopeLocation::new("photos", "")?.path().segments());
        assert_ne!(ScopeLocation::new("photos", "/x")?, ScopeLocation::new("photos", "/x/")?);
        assert_ne!(ScopeLocation::new("photos", "/x")?, ScopeLocation::new("videos", "/x")?);
        assert_eq!(ScopeLocation::new("photos", "/x")?, ScopeLocation::new("photos", "/x")?);
        // `parse` reads back what `value` gives.
        for value in ["photos", "photos/", "photos/x", "photos/a/../b/./"] {
            assert_eq!(parse(value)?.value(), value);
        }
        Ok(())
    }

    #[test]
    fn a_location_with_an_invalid_library_id_or_path_is_invalid_input_test() {
        let long = "a".repeat(65);
        for library_id in ["", ".", "..", "a b", "a/b", "ph\"otos", "フォト", long.as_str()] {
            assert_eq!(*ScopeLocation::new(library_id, "/").unwrap_err().kind(), ErrorKind::InvalidInput, "{library_id:?}");
        }
        for path in ["/..", "/a/../..", "/a\\b", "/C:/x", "/a\0b"] {
            assert_eq!(*ScopeLocation::new("photos", path).unwrap_err().kind(), ErrorKind::InvalidInput, "{path:?}");
        }
        assert!(ScopeLocation::new(&"a".repeat(64), "/").is_ok());
        assert!(ScopeLocation::new("A.b_c-1", "/").is_ok());
        // A Library that is not configured is not a malformed location.
        assert!(ScopeLocation::new("nolibrary", "/x").is_ok());
    }

    #[test]
    fn a_scope_of_locations_has_one_to_sixty_four_test() {
        let locations = |count: usize| (0..count).map(|number| ScopeLocation::new("photos", &format!("/{number}")).unwrap()).collect::<Vec<_>>();
        assert_eq!(Scope::new(locations(1), true, false).unwrap().locations().len(), 1);
        assert_eq!(Scope::new(locations(64), true, false).unwrap().locations().len(), 64);
        assert_eq!(*Scope::new(locations(65), true, false).unwrap_err().kind(), ErrorKind::InvalidInput);
        assert_eq!(*Scope::new(Vec::new(), true, false).unwrap_err().kind(), ErrorKind::InvalidInput);
    }

    #[test]
    fn a_missing_location_given_twice_is_named_once_as_given_test() {
        let missing = |value: &str| LocationResolution::Missing(parse(value).unwrap());
        let scope = Scope::new(vec![parse("photos").unwrap()], true, false).unwrap();
        let resolved = ResolvedScope::new(
            vec![
                missing("photos/gone"),
                missing("nolibrary/x"),
                missing("photos/gone"),
                missing("photos/gone/"),
                missing("photos/x/../gone"),
            ],
            &scope,
        );
        assert_eq!(
            resolved.missing().iter().map(ScopeLocation::value).collect::<Vec<_>>(),
            ["photos/gone", "nolibrary/x", "photos/gone/", "photos/x/../gone"],
            "identical locations once, the others as they were given"
        );
        assert!(resolved.locations().is_empty());
    }

    #[test]
    fn a_scope_has_one_to_sixty_four_locations_test() {
        let values = |count: usize| (0..count).map(|number| format!("photos/{number}")).collect::<Vec<_>>();
        assert_eq!(Scope::parse(&values(1), true, false).unwrap().locations().len(), 1);
        assert_eq!(Scope::parse(&values(64), true, false).unwrap().locations().len(), 64);
        assert_eq!(*Scope::parse(&values(65), true, false).unwrap_err().kind(), ErrorKind::InvalidInput);
        assert_eq!(*Scope::parse(&[], true, false).unwrap_err().kind(), ErrorKind::InvalidInput);
        assert_eq!(
            *Scope::parse(&["photos".to_string(), "".to_string()], true, false).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
        let scope = Scope::parse(&["b/x".to_string(), "a".to_string()], true, true).unwrap();
        assert_eq!(
            scope.locations().iter().map(ScopeLocation::value).collect::<Vec<_>>(),
            ["b/x", "a"],
            "the order is the order given"
        );
        assert!(scope.recursive() && scope.inside_archives());
    }

    #[test]
    fn a_location_covers_itself_and_the_locations_under_it_test() {
        let recursive = scope(true, false);
        let upper = place("a", "/x", &[]);
        assert!(upper.covers(&upper, &recursive));
        assert!(upper.covers(&place("a", "/x/y", &[]), &recursive));
        assert!(upper.covers(&place("a", "/x/y/z", &[]), &recursive));
        assert!(!upper.covers(&place("a", "/xy", &[]), &recursive), "/xy is not under /x");
        assert!(!upper.covers(&place("a", "/", &[]), &recursive), "a location does not cover the one above it");
        assert!(!upper.covers(&place("a", "/other", &[]), &recursive));
        assert!(!upper.covers(&place("b", "/x/y", &[]), &recursive), "another Library is another location");
        assert!(place("a", "/", &[]).covers(&place("a", "/x/y", &[]), &recursive));
        assert!(place("a", "/", &[]).covers(&place("a", "/", &[]), &recursive));
    }

    #[test]
    fn a_location_of_a_listing_of_direct_children_covers_only_itself_test() {
        let flat = scope(false, false);
        let upper = place("a", "/x", &[]);
        assert!(upper.covers(&upper, &flat));
        assert!(!upper.covers(&place("a", "/x/y", &[]), &flat));
        let flat_with_insides = scope(false, true);
        assert!(!upper.covers(&place("a", "/x/y", &[]), &flat_with_insides));
    }

    #[test]
    fn an_archive_boundary_stops_a_location_from_covering_without_the_insides_test() {
        let archive_location = place("a", "/pack.7z", &["/pack.7z"]);
        let inside = place("a", "/pack.7z/dir", &["/pack.7z"]);
        let nested = place("a", "/pack.7z/nested.7z/dir", &["/pack.7z", "/pack.7z/nested.7z"]);
        let root = place("a", "/", &[]);
        let without = scope(true, false);
        let with = scope(true, true);

        // The root lists the archive as one Entry without the insides, so a location that is the archive or is inside it adds what the root does not list.
        assert!(!root.covers(&archive_location, &without));
        assert!(!root.covers(&inside, &without));
        assert!(!root.covers(&nested, &without));
        assert!(root.covers(&archive_location, &with));
        assert!(root.covers(&inside, &with));
        assert!(root.covers(&nested, &with));

        // The same archive twice is the same location, and a location inside the archive below the archive location has no boundary between them.
        assert!(archive_location.covers(&archive_location, &without));
        assert!(archive_location.covers(&inside, &without));
        assert!(archive_location.covers(&inside, &with));
        // A nested archive is a boundary under the archive location.
        assert!(!archive_location.covers(&nested, &without));
        assert!(archive_location.covers(&nested, &with));
        assert!(inside.covers(&place("a", "/pack.7z/dir/deeper", &["/pack.7z"]), &without));
        // A folder location below a folder location has no boundary even when an archive is elsewhere in the Library.
        assert!(place("a", "/x", &[]).covers(&place("a", "/x/y", &[]), &without));
    }
}
