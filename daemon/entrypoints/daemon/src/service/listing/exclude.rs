use std::collections::{HashMap, HashSet};

use glob::{MatchOptions, Pattern};

use crate::{config::LibraryConfig, prelude::*};

/// How many patterns a listing accepts at most.
pub const MAX_EXCLUDE_PATTERNS: usize = 64;
/// How long one pattern is at most.
pub const MAX_EXCLUDE_PATTERN_LENGTH: usize = 4096;

const MATCH_OPTIONS: MatchOptions = MatchOptions {
    case_sensitive: false,
    require_literal_separator: true,
    require_literal_leading_dot: false,
};

/// The exclusion patterns that apply to one Library, already stripped of a Library-name prefix.
///
/// A pattern ending in `/**` also leaves out the folder before it, so its prefix is compiled as a pattern of its own.
#[derive(Clone, Debug, Default)]
pub struct ExcludePatterns {
    raw: Vec<String>,
    compiled: Vec<Pattern>,
}

impl ExcludePatterns {
    /// Checks and compiles `patterns`. A pattern must be a valid glob, and at most `MAX_EXCLUDE_PATTERNS` are accepted.
    pub fn parse(patterns: &[String]) -> Result<Self> {
        if patterns.len() > MAX_EXCLUDE_PATTERNS {
            return Err(Error::new(ErrorKind::InvalidInput).with_message(format!("a scope has at most {MAX_EXCLUDE_PATTERNS} exclusion patterns: {}", patterns.len())));
        }
        let mut raw = Vec::with_capacity(patterns.len());
        let mut compiled = Vec::new();
        for pattern in patterns {
            let trimmed = pattern.trim();
            if trimmed.is_empty() || trimmed.chars().count() > MAX_EXCLUDE_PATTERN_LENGTH {
                return Err(Error::new(ErrorKind::InvalidInput).with_message(format!("an exclusion pattern must have 1 to {MAX_EXCLUDE_PATTERN_LENGTH} characters")));
            }
            for expanded in Self::expand_braces(trimmed)? {
                compiled.push(Self::compile(&expanded)?);
                if let Some(prefix) = expanded.strip_suffix("/**")
                    && !prefix.is_empty()
                {
                    compiled.push(Self::compile(prefix)?);
                }
            }
            raw.push(trimmed.to_string());
        }
        Ok(Self { raw, compiled })
    }

    /// The patterns as they were given, with whitespace trimmed and Library prefixes removed.
    pub fn raw(&self) -> &[String] {
        &self.raw
    }

    pub fn is_empty(&self) -> bool {
        self.compiled.is_empty()
    }

    /// Whether `path` or one of its ancestors matches a pattern. A matching folder therefore leaves out everything under it.
    pub fn is_excluded(&self, path: &str) -> bool {
        if self.compiled.is_empty() {
            return false;
        }
        let clean = path.trim_matches('/');
        let segments = if clean.is_empty() { Vec::new() } else { clean.split('/').collect::<Vec<_>>() };
        for end in 0..=segments.len() {
            let prefix = segments[..end].join("/");
            if self.compiled.iter().any(|pattern| pattern.matches_with(&prefix, MATCH_OPTIONS)) {
                return true;
            }
        }
        false
    }

    fn compile(pattern: &str) -> Result<Pattern> {
        Pattern::new(pattern).map_err(|error| Error::new(ErrorKind::InvalidInput).with_message(format!("invalid exclusion pattern {pattern:?}: {error}")))
    }

    /// Expands `{a,b}` alternatives. A brace without a comma still selects its content.
    fn expand_braces(pattern: &str) -> Result<Vec<String>> {
        let Some(start) = pattern.find('{') else {
            return Ok(vec![pattern.to_string()]);
        };
        let mut depth = 0usize;
        let mut end = None;
        for (offset, character) in pattern[start..].char_indices() {
            match character {
                '{' => depth += 1,
                '}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        end = Some(start + offset);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            return Err(Error::new(ErrorKind::InvalidInput).with_message(format!("unclosed brace in exclusion pattern {pattern:?}")));
        };
        let head = &pattern[..start];
        let body = &pattern[start + 1..end];
        let tail = &pattern[end + 1..];
        let mut parts = Vec::new();
        let mut depth = 0usize;
        let mut last = 0;
        for (offset, character) in body.char_indices() {
            match character {
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    parts.push(&body[last..offset]);
                    last = offset + 1;
                }
                _ => {}
            }
        }
        parts.push(&body[last..]);
        let mut expanded = Vec::new();
        for part in parts {
            for value in Self::expand_braces(&format!("{head}{part}{tail}"))? {
                expanded.push(value);
                if expanded.len() > 256 {
                    return Err(Error::new(ErrorKind::InvalidInput).with_message("an exclusion pattern expands to too many patterns"));
                }
            }
        }
        Ok(expanded)
    }
}

/// The exclusion patterns a Scope names, before they are resolved against the Library names.
#[derive(Clone, Debug, Default)]
pub struct ExcludePatternBook {
    raw: Vec<String>,
    names: HashMap<String, String>,
    known_names: HashSet<String>,
}

impl ExcludePatternBook {
    /// Checks `patterns` and remembers the configured Library names, which decide whether the first segment scopes a pattern.
    pub fn parse(patterns: &[String], libraries: &[LibraryConfig]) -> Result<Self> {
        // Validate every pattern as a glob even when a Library prefix hides it from one Library.
        ExcludePatterns::parse(patterns)?;
        let names = libraries.iter().map(|library| (library.id.clone(), library.name.clone())).collect::<HashMap<_, _>>();
        let known_names = names.values().cloned().collect::<HashSet<_>>();
        Ok(Self {
            raw: patterns.iter().map(|pattern| pattern.trim().to_string()).collect(),
            names,
            known_names,
        })
    }

    /// The patterns that apply to `library_id`, with a Library-name prefix removed.
    pub fn for_library(&self, library_id: &str) -> Result<ExcludePatterns> {
        let name = self.names.get(library_id);
        let mut effective = Vec::new();
        for pattern in &self.raw {
            let (first, rest) = pattern.find('/').map_or((pattern.as_str(), None), |index| (&pattern[..index], Some(&pattern[index + 1..])));
            if self.known_names.contains(first) {
                if name.is_some_and(|name| name == first) {
                    effective.push(if rest.is_none_or(|rest| rest.is_empty()) { "**" } else { rest.unwrap_or_default() }.to_string());
                }
            } else {
                effective.push(pattern.clone());
            }
        }
        ExcludePatterns::parse(&effective)
    }

    /// Whether `path` of `library_id` is excluded.
    pub fn is_excluded(&self, library_id: &str, path: &str) -> bool {
        self.for_library(library_id).map(|patterns| patterns.is_excluded(path)).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use omnius_pxna_engine::model::ShelfScope;
    use testresult::TestResult;

    use super::*;

    fn library(id: &str, name: &str) -> LibraryConfig {
        LibraryConfig {
            id: id.to_string(),
            name: name.to_string(),
            path: std::path::PathBuf::from("/tmp"),
            readonly: false,
        }
    }

    fn patterns(values: &[&str]) -> TestResult<ExcludePatterns> {
        Ok(ExcludePatterns::parse(&values.iter().map(|value| value.to_string()).collect::<Vec<_>>())?)
    }

    #[test]
    fn a_star_stays_in_one_segment_and_a_double_star_crosses_segments_test() -> TestResult {
        let one = patterns(&["a/*.tmp"])?;
        assert!(one.is_excluded("a/x.tmp"));
        assert!(!one.is_excluded("a/b/x.tmp"));
        let all = patterns(&["a/**/*.tmp"])?;
        assert!(all.is_excluded("a/b/x.tmp"));
        Ok(())
    }

    #[test]
    fn the_other_glob_forms_match_case_insensitively_test() -> TestResult {
        let set = patterns(&["**/?.txt", "**/[ab].png", "**/{one,two}.jpg"])?;
        assert!(set.is_excluded("x/Q.txt"));
        assert!(set.is_excluded("x/a.PNG"));
        assert!(set.is_excluded("x/Two.JPG"));
        assert!(!set.is_excluded("x/long.txt"));
        Ok(())
    }

    #[test]
    fn a_trailing_double_star_excludes_its_folder_and_a_partial_pattern_does_not_test() -> TestResult {
        let all = patterns(&["**/@eaDir/**"])?;
        assert!(all.is_excluded("@eaDir"));
        assert!(all.is_excluded("a/@eaDir/x.jpg"));
        let files = patterns(&["**/cache/*.tmp"])?;
        assert!(!files.is_excluded("cache"));
        assert!(files.is_excluded("cache/x.tmp"));
        assert!(!files.is_excluded("cache/x.txt"));
        assert!(files.is_excluded("cache/folder.tmp"));
        assert!(files.is_excluded("cache/folder.tmp/a.txt"));
        Ok(())
    }

    #[test]
    fn a_library_name_scopes_a_pattern_and_a_leading_double_star_forces_every_library_test() -> TestResult {
        let book = ExcludePatternBook::parse(
            &["Contents/cache/**".to_string(), "**/Contents/cache/**".to_string()],
            &[library("contents", "Contents"), library("other", "Other")],
        )?;
        assert!(book.is_excluded("contents", "cache/x"));
        assert!(!book.is_excluded("other", "cache/x"));
        assert!(book.is_excluded("other", "Contents/cache/x"));
        assert_eq!(book.for_library("contents")?.raw(), ["cache/**".to_string(), "**/Contents/cache/**".to_string()]);
        Ok(())
    }

    #[test]
    fn an_invalid_pattern_is_refused_test() {
        assert!(ExcludePatterns::parse(&["[".to_string()]).is_err());
        assert!(ExcludePatterns::parse(&["{a,b".to_string()]).is_err());
        assert!(ExcludePatterns::parse(&vec!["**".to_string(); MAX_EXCLUDE_PATTERNS + 1]).is_err());
        assert_eq!(ShelfScope::MAX_EXCLUDE_PATTERNS, MAX_EXCLUDE_PATTERNS);
    }
}
