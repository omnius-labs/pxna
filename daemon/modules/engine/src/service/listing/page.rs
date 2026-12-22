use crate::model::{Entry, EntrySummary};

use crate::prelude::*;
use serde::{Deserialize, Serialize};

/// One page of the summary of a folder's direct children, cut from its summary snapshot by `offset`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryPage {
    pub entries: Vec<EntrySummary>,
    pub total_count: u64,
    pub offset: u64,
    pub snapshot: String,
}

impl SummaryPage {
    pub fn new(entries: Vec<EntrySummary>, total_count: u64, offset: u64, snapshot: String) -> Self {
        Self {
            entries,
            total_count,
            offset,
            snapshot,
        }
    }
}

/// The metadata of one requested path: the Entry, or the error kind of its failure.
#[derive(Debug, Clone)]
pub struct EntryDetail {
    pub path: String,
    pub detail: Option<Entry>,
    pub error: Option<std::sync::Arc<Error>>,
}

impl EntryDetail {
    pub fn new(path: String) -> Self {
        Self { path, detail: None, error: None }
    }
}

/// The conditions of the summary of a folder's direct children.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SummaryQuery {
    pub offset: Option<u64>,
    pub query: Option<String>,
    pub limit: Option<u32>,
    pub sort: Option<String>,
    pub order: Option<String>,
    pub include_hidden: Option<bool>,
    pub folders_first: Option<bool>,
    pub folders_only: Option<bool>,
}
