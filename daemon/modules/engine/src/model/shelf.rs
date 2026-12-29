use serde::{Deserialize, Serialize};

use crate::{
    model::{ArchiveOpen, DisplaySet, SortPreference, ThumbnailShape},
    prelude::*,
};

/// How a listing is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DisplayLayout {
    Grid,
    List,
    Timeline,
}

/// The display values chosen by the width of the screen. An unset value is taken from the layer below.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayValueSet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<DisplayLayout>,
    /// The size step of a tile, in the range of the display preferences.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile_size: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail_shape: Option<ThumbnailShape>,
}

/// The display values a Shelf or the settings of a folder hold, in the shape of the display preferences with every value optional.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayValues {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wide: Option<DisplayValueSet>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narrow: Option<DisplayValueSet>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<SortPreference>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_open: Option<ArchiveOpen>,
}

/// Which of two kinds a Shelf is: the Layout of a normal Shelf is the grid or the list, and a timeline Shelf lists in the timeline Layout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShelfType {
    #[default]
    Normal,
    Timeline,
}

impl ShelfType {
    /// The name the type is stored and sent by.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Timeline => "timeline",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "normal" => Ok(Self::Normal),
            "timeline" => Ok(Self::Timeline),
            other => Err(Error::new(ErrorKind::InvalidInput).with_internal_message(format!("unknown shelf type: {other:?}"))),
        }
    }
}

/// One location of a Shelf: a Library and a Library-relative path in normal form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfLocation {
    pub library_id: String,
    pub path: String,
}

/// The locations and exclusion patterns a Shelf saves. The Shelf type decides whether descendants and the insides of archives are read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfScope {
    pub locations: Vec<ShelfLocation>,
    /// Glob patterns matched against Library-relative paths, in the order given.
    pub exclude_patterns: Vec<String>,
}

impl ShelfScope {
    pub const MAX_EXCLUDE_PATTERNS: usize = 64;
    pub const MAX_EXCLUDE_PATTERN_LENGTH: usize = 4096;

    /// The six patterns a new Shelf starts with when the request omits its patterns.
    pub const DEFAULT_EXCLUDE_PATTERNS: [&'static str; 6] = ["**/@eaDir/**", "**/._*", "**/#recycle/**", "**/#snapshot/**", "**/.stversions/**", "**/.stfolder/**"];

    /// Trims the patterns and checks their count and length. Whether each is a valid glob is checked by the daemon.
    pub fn normalized(&self) -> Result<Self> {
        if self.exclude_patterns.len() > Self::MAX_EXCLUDE_PATTERNS {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message(format!(
                "a shelf has at most {} exclusion patterns: {}",
                Self::MAX_EXCLUDE_PATTERNS,
                self.exclude_patterns.len()
            )));
        }
        let mut patterns = Vec::with_capacity(self.exclude_patterns.len());
        for pattern in &self.exclude_patterns {
            let trimmed = pattern.trim();
            if trimmed.is_empty() || trimmed.chars().count() > Self::MAX_EXCLUDE_PATTERN_LENGTH {
                return Err(
                    Error::new(ErrorKind::InvalidInput).with_internal_message(format!("an exclusion pattern must have 1 to {} characters", Self::MAX_EXCLUDE_PATTERN_LENGTH))
                );
            }
            patterns.push(trimmed.to_string());
        }
        Ok(Self {
            locations: self.locations.clone(),
            exclude_patterns: patterns,
        })
    }
}

/// The Filter of a Shelf, kept as it was given. Whether it can be listed is checked by whoever saves it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShelfFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<String>>,
}

/// The display values saved for one folder, named by its Library and its Library-relative path in normal form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderSetting {
    pub library_id: String,
    pub path: String,
    pub display: DisplayValues,
}

/// What a client saves as a Shelf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfInput {
    pub name: String,
    pub shelf_type: ShelfType,
    pub scope: ShelfScope,
    pub filter: ShelfFilter,
    pub display: DisplayValues,
}

/// A saved Shelf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shelf {
    pub id: String,
    pub name: String,
    pub shelf_type: ShelfType,
    pub scope: ShelfScope,
    pub filter: ShelfFilter,
    pub display: DisplayValues,
}

impl DisplayValues {
    /// Checks the values of folder settings and of a Shelf, whose Layout is the grid or the list: the timeline Layout is the Shelf type's.
    pub fn validate_for_grid_or_list(&self) -> Result<()> {
        if [self.wide, self.narrow].into_iter().flatten().any(|set| set.view == Some(DisplayLayout::Timeline)) {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message("the timeline layout is given by the shelf type, not by a layout value"));
        }
        self.validate()
    }

    pub fn validate(&self) -> Result<()> {
        for (name, set) in [("wide", self.wide), ("narrow", self.narrow)] {
            if let Some(tile_size) = set.and_then(|set| set.tile_size)
                && !(DisplaySet::MIN_TILE_SIZE..=DisplaySet::MAX_TILE_SIZE).contains(&tile_size)
            {
                return Err(Error::new(ErrorKind::InvalidInput).with_internal_message(format!(
                    "{name}.tileSize must be between {} and {}",
                    DisplaySet::MIN_TILE_SIZE,
                    DisplaySet::MAX_TILE_SIZE
                )));
            }
        }
        Ok(())
    }
}

impl ShelfInput {
    pub const MAX_NAME_LENGTH: usize = 100;

    /// Checks what can be checked without listing, and trims the name.
    pub fn normalized(&self) -> Result<Self> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > Self::MAX_NAME_LENGTH {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message(format!("name must have 1 to {} characters", Self::MAX_NAME_LENGTH)));
        }
        self.display.validate_for_grid_or_list()?;
        Ok(Self {
            name: name.to_string(),
            scope: self.scope.normalized()?,
            ..self.clone()
        })
    }

    /// The default Shelf over `locations`: the timeline of the images and videos under them, including those inside archives.
    pub fn default_shelf(locations: &[ShelfLocation]) -> Self {
        Self {
            name: "Timeline".to_string(),
            shelf_type: ShelfType::Timeline,
            scope: ShelfScope {
                locations: locations.to_vec(),
                exclude_patterns: ShelfScope::DEFAULT_EXCLUDE_PATTERNS.iter().map(|pattern| pattern.to_string()).collect(),
            },
            filter: ShelfFilter {
                kinds: Some(vec!["image".to_string(), "video".to_string()]),
                ..ShelfFilter::default()
            },
            display: DisplayValues::default(),
        }
    }
}
