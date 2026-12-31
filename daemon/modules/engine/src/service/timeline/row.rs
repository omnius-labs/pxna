use std::cmp::Reverse;

use jiff::Timestamp;

use crate::prelude::*;

use super::TimelineDate;

/// The kind of an Entry in the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineKind {
    Image,
    Video,
}

impl TimelineKind {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
        }
    }

    pub(super) fn parse(value: &str) -> Result<Self> {
        match value {
            "image" => Ok(Self::Image),
            "video" => Ok(Self::Video),
            _ => Err(Error::new(ErrorKind::InvalidFormat).with_message(format!("unknown timeline kind: {value}"))),
        }
    }
}

/// The row of an Entry in the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineRow {
    /// The Library-relative path. For an Entry inside an archive, the path inside it follows the archive's.
    pub path: String,
    /// The Library-relative path of the local file that the row belongs to, which is the outermost archive or the Entry itself.
    pub file_path: String,
    pub kind: TimelineKind,
    pub date: TimelineDate,
    pub size: u64,
    pub modified: Option<Timestamp>,
    pub readonly: bool,
}

/// What a local file was when it was read, which decides whether it has to be read again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineFileVersion {
    /// The size and the modification time, in nanoseconds of UNIX time, of an image or a video.
    Media { size: u64, modified_ns: i64 },
    /// The `ArchiveIdentity` of an archive that was read to the end.
    Archive(String),
    /// An archive whose first rows are published before it is read to the end. It equals no version of a file, so an archive whose reading was
    /// interrupted is read again.
    UnfinishedArchive,
}

/// What aggregation applies to the index in one write, from the first field to the last.
#[derive(Debug, Default)]
pub(crate) struct TimelineBatch {
    /// The files that were not read again. Only their generation is recorded.
    pub touched: Vec<String>,
    /// The files that were read again. All rows of the Entries that belong to them are deleted.
    pub replaced: Vec<String>,
    /// The files with the versions that were read. The current generation is recorded.
    pub files: Vec<(String, TimelineFileVersion)>,
    /// The rows of the Entries to add.
    pub rows: Vec<TimelineRow>,
}

impl TimelineBatch {
    pub fn is_empty(&self) -> bool {
        self.touched.is_empty() && self.replaced.is_empty() && self.files.is_empty() && self.rows.is_empty()
    }
}

/// The row of an Entry on a page, with its Library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineListedRow {
    pub library: String,
    pub row: TimelineRow,
}

impl TimelineListedRow {
    /// Puts `rows` in the order of the sequence, newest timeline date first and then by Library id and path, and keeps a row that several
    /// sources read once.
    pub(super) fn merge(mut rows: Vec<Self>) -> Vec<Self> {
        rows.sort_by_cached_key(|listed| (Reverse(listed.row.date.text()), listed.library.clone(), listed.row.path.clone()));
        rows.dedup_by(|later, earlier| later.library == earlier.library && later.row.path == earlier.row.path);
        rows
    }
}
