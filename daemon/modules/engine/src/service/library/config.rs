use std::path::PathBuf;

use crate::prelude::*;

const LIBRARY_ID_MAX_LENGTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryConfig {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub readonly: bool,
}

impl LibraryConfig {
    /// Whether `id` is of the form a configured Library id has: 1 to `LIBRARY_ID_MAX_LENGTH` characters of `[A-Za-z0-9._-]`, and not a dot segment.
    pub fn is_valid_id(id: &str) -> bool {
        !id.is_empty() && id.len() <= LIBRARY_ID_MAX_LENGTH && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) && !matches!(id, "." | "..")
    }

    // A library id is used as a URL path segment, so a misconfigured one must fail
    // at startup instead of breaking routing once the daemon is serving.
    pub fn validate_id(id: &str) -> Result<()> {
        // クライアントや中継が URL の dot segment を除去すると、その Library へルーティングできなくなる。
        if matches!(id, "." | "..") {
            return Err(Error::new(ErrorKind::InvalidFormat).with_message(format!("library id must not be a dot segment: {id:?}")));
        }
        if !Self::is_valid_id(id) {
            return Err(Error::new(ErrorKind::InvalidFormat).with_message(format!("library id must be 1-{LIBRARY_ID_MAX_LENGTH} characters of [A-Za-z0-9._-]: {id:?}")));
        }

        Ok(())
    }

    /// 同じ id が 2 つあると、後に書いた Library だけが使われ、先の Library は黙って API から見えなくなる。
    pub fn validate_unique_ids(libraries: &[LibraryConfig]) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        for library in libraries {
            if !seen.insert(library.id.as_str()) {
                return Err(Error::new(ErrorKind::InvalidFormat).with_message(format!("library id is duplicated: {:?}", library.id)));
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_id_is_a_url_path_segment_of_limited_length() {
        let longest = "a".repeat(LIBRARY_ID_MAX_LENGTH);
        for id in ["photos", "a.b_c-1", "..photos", longest.as_str()] {
            assert!(LibraryConfig::validate_id(id).is_ok(), "{id:?}");
        }
        let too_long = "a".repeat(LIBRARY_ID_MAX_LENGTH + 1);
        for id in ["", ".", "..", "a b", "photos/2026", "フォト", too_long.as_str()] {
            let error = LibraryConfig::validate_id(id).expect_err(id);
            assert_eq!(*error.kind(), ErrorKind::InvalidFormat, "{id:?}");
        }
    }
}
