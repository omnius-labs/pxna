//! What the daemon tracks about an Operation, and what a caller asks of one, as values that no transport defines.
use std::sync::Arc;

use jiff::Timestamp;
use omnius_pxna_engine::model::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationKind {
    Copy,
    Move,
    Delete,
    TimelineScan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl OperationStatus {
    // omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
    #[cfg(test)]
    pub fn is_finished(self) -> bool {
        !matches!(self, Self::Pending | Self::Running)
    }
}

/// Why an Entry of an Operation was not processed. The transport decides how a cause is presented.
#[derive(Debug, Clone)]
pub enum FailureCause {
    Error(Arc<omnius_pxna_engine::Error>),
    ScanFailed,
}

#[derive(Debug, Clone)]
pub struct EntryFailure {
    pub path: String,
    pub cause: FailureCause,
}

/// The progress and the result of one Operation.
#[derive(Debug, Clone)]
pub struct OperationState {
    pub id: String,
    pub kind: OperationKind,
    pub status: OperationStatus,
    pub library_id: String,
    pub destination_library_id: Option<String>,
    pub result_entries: Option<Vec<Entry>>,
    pub processed_count: u64,
    pub skipped_count: u64,
    pub failed_entries: Vec<EntryFailure>,
    pub created_at: Timestamp,
    pub finished_at: Option<Timestamp>,
}

impl OperationState {
    pub fn new(id: String, kind: OperationKind, library_id: String) -> Self {
        Self {
            id,
            kind,
            status: OperationStatus::Pending,
            library_id,
            destination_library_id: None,
            result_entries: None,
            processed_count: 0,
            skipped_count: 0,
            failed_entries: Vec::new(),
            created_at: Timestamp::now(),
            finished_at: None,
        }
    }
}
