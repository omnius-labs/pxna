use crate::prelude::*;

use super::TimelineDate;

/// A position between pages: the timeline date, the Library, and the Library-relative path of the Entry at the edge of a page.
///
/// Entries of the same timeline date are ordered by Library id and then by Library-relative path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineCursor {
    pub date: String,
    pub library: String,
    pub path: String,
}

impl TimelineCursor {
    const DATE_LENGTH: usize = "YYYY-MM-DDTHH:MM:SS".len();

    /// Reads the 19 characters of the timeline date followed by the Library id and the Library-relative path.
    ///
    /// A Library id has no `/`, so the path begins at the first `/` after the date.
    pub fn parse(value: &str) -> Result<Self> {
        let invalid = || Error::new(ErrorKind::InvalidInput).with_public_message("invalid timeline cursor");
        let date = value.get(..Self::DATE_LENGTH).ok_or_else(invalid)?;
        let rest = value.get(Self::DATE_LENGTH..).ok_or_else(invalid)?;
        TimelineDate::parse(date, "exif", None).map_err(|_| invalid())?;
        let slash = rest.find('/').ok_or_else(invalid)?;
        let (library, path) = rest.split_at(slash);
        if library.is_empty() {
            return Err(invalid());
        }
        Ok(Self {
            date: date.to_string(),
            library: library.to_string(),
            path: path.to_string(),
        })
    }

    pub fn encode(&self) -> String {
        format!("{}{}{}", self.date, self.library, self.path)
    }
}

/// Where a page is read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineAnchor {
    /// From the newest Entry.
    Newest,
    /// The Entries older than the cursor.
    After(TimelineCursor),
    /// The Entries newer than the cursor.
    Before(TimelineCursor),
    /// From the newest Entry of the month `YYYY-MM`, or from the ones before the month when it has none.
    Month(String),
    /// The Entries around the one at a Library-relative path of a Library, with it in the middle.
    Around { library: String, path: String },
}
