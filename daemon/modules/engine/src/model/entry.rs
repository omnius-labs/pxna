use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// An Entry as a Library names it: a path joined across archive boundaries, with the details of what stands there.
///
/// This is the value that listings, searches and the timeline pass around. A transport turns it into its own representation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub name: String,
    pub metadata: EntryMetadata,
    pub form: EntryForm,
}

impl Entry {
    pub fn new(path: impl Into<String>, name: impl Into<String>, metadata: EntryMetadata, form: EntryForm) -> Self {
        Self {
            path: path.into(),
            name: name.into(),
            metadata,
            form,
        }
    }

    pub fn kind(&self) -> EntryType {
        self.form.kind()
    }

    /// Whether the Entry is read as a folder: a folder, or a file that can be opened as an archive.
    pub fn is_folder_like(&self) -> bool {
        matches!(self.form, EntryForm::Folder { .. } | EntryForm::File { archive: true })
    }

    pub fn is_archive(&self) -> bool {
        matches!(self.form, EntryForm::File { archive: true })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryMetadata {
    pub size: u64,
    pub readonly: bool,
    pub created_at: Option<Timestamp>,
    pub modified_at: Option<Timestamp>,
    pub accessed_at: Option<Timestamp>,
    pub content_type: Option<String>,
}

impl EntryMetadata {
    pub fn new(size: u64, readonly: bool) -> Self {
        Self {
            size,
            readonly,
            created_at: None,
            modified_at: None,
            accessed_at: None,
            content_type: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryType {
    File,
    Folder,
    Link,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryForm {
    /// `archive` is the hint that the file can be opened as an archive.
    File { archive: bool },
    /// `has_children` is `None` until the folder has been probed.
    Folder { has_children: Option<bool> },
    /// `target` is `None` when it cannot be followed to a path inside the Library.
    Link { target: Option<LinkTarget> },
}

impl EntryForm {
    pub fn kind(&self) -> EntryType {
        match self {
            Self::File { .. } => EntryType::File,
            Self::Folder { .. } => EntryType::Folder,
            Self::Link { .. } => EntryType::Link,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkTarget {
    pub path: String,
    pub kind: EntryType,
}

/// A name and a kind, listed without waiting for the attributes of the Entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntrySummary {
    pub path: String,
    pub name: String,
    pub kind: EntryType,
    pub archive: bool,
}

impl EntrySummary {
    pub fn new(path: impl Into<String>, name: impl Into<String>, kind: EntryType, archive: bool) -> Self {
        Self {
            path: path.into(),
            name: name.into(),
            kind,
            archive,
        }
    }
}

/// Which face of an Entry a caller names: the folder, which is an archive's root for an archive file, or the file itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryView {
    Folder,
    File,
}
