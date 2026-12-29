//! The wire representation of the values that use cases and the engine pass around.
//!
//! These types belong to other crates, so the conversion is a trait of this module rather than a `From` implementation.
use omnius_pxna_engine::model::{Entry, EntryForm, EntrySummary, EntryType};
use omnius_pxna_engine::service::library::LibraryConfig;
use omnius_pxna_engine::service::{
    library::ChildProbe,
    upload::{UploadState, UploadStatus},
};
use omnius_pxna_interface::{models, types::Nullable};

use crate::interface::error::ApiError;
use crate::usecase::operation::{EntryFailure, OperationKind, OperationState, OperationStatus};

pub trait Wire {
    type Model;

    fn wire(&self) -> Self::Model;
}

impl Wire for EntryType {
    type Model = models::FileSystemEntryKind;

    fn wire(&self) -> Self::Model {
        match self {
            EntryType::File => models::FileSystemEntryKind::File,
            EntryType::Folder => models::FileSystemEntryKind::Folder,
            EntryType::Link => models::FileSystemEntryKind::Link,
        }
    }
}

impl Wire for Entry {
    type Model = models::FileSystemEntry;

    fn wire(&self) -> Self::Model {
        let mut metadata = models::FileSystemMetadata::new(self.metadata.size, self.metadata.readonly);
        metadata.created_at = self.metadata.created_at.map(Nullable::Present);
        metadata.modified_at = self.metadata.modified_at.map(Nullable::Present);
        metadata.accessed_at = self.metadata.accessed_at.map(Nullable::Present);
        metadata.content_type = self.metadata.content_type.clone().map(Nullable::Present);

        let mut entry = models::FileSystemEntry::new(self.path.clone(), self.name.clone(), metadata, self.kind().wire());
        match &self.form {
            EntryForm::File { archive } => entry.file = Some(Nullable::Present(models::FileSystemEntryFileDetail::new(*archive))),
            EntryForm::Folder { has_children } => {
                let mut folder = models::FileSystemEntryFolderDetail::new();
                folder.has_children = has_children.map(Nullable::Present);
                entry.folder = Some(Nullable::Present(folder));
            }
            EntryForm::Link { target } => {
                let mut link = models::FileSystemEntryLinkDetail::new();
                link.target_kind = Some(target.as_ref().map(|target| Nullable::Present(target.kind.wire())).unwrap_or(Nullable::Null));
                link.target_path = Some(target.as_ref().map(|target| Nullable::Present(target.path.clone())).unwrap_or(Nullable::Null));
                entry.link = Some(Nullable::Present(link));
            }
        }
        entry
    }
}

impl Wire for EntrySummary {
    type Model = models::FileSystemEntrySummary;

    fn wire(&self) -> Self::Model {
        models::FileSystemEntrySummary::new(self.path.clone(), self.name.clone(), self.kind.wire(), self.archive)
    }
}

impl Wire for UploadStatus {
    type Model = models::UploadStatus;

    fn wire(&self) -> Self::Model {
        match self {
            UploadStatus::Active => models::UploadStatus::Active,
            UploadStatus::Committed => models::UploadStatus::Committed,
            UploadStatus::Aborted => models::UploadStatus::Aborted,
            UploadStatus::Expired => models::UploadStatus::Expired,
        }
    }
}

impl Wire for UploadState {
    type Model = models::Upload;

    fn wire(&self) -> Self::Model {
        models::Upload::new(self.id.clone(), self.path.clone(), self.size, self.committed_size, self.status.wire(), self.expires_at)
    }
}

impl Wire for OperationKind {
    type Model = models::OperationKind;

    fn wire(&self) -> Self::Model {
        match self {
            OperationKind::Copy => models::OperationKind::Copy,
            OperationKind::Move => models::OperationKind::Move,
            OperationKind::Delete => models::OperationKind::Delete,
            OperationKind::TimelineScan => models::OperationKind::TimelineScan,
        }
    }
}

impl Wire for OperationStatus {
    type Model = models::OperationStatus;

    fn wire(&self) -> Self::Model {
        match self {
            OperationStatus::Pending => models::OperationStatus::Pending,
            OperationStatus::Running => models::OperationStatus::Running,
            OperationStatus::Succeeded => models::OperationStatus::Succeeded,
            OperationStatus::Failed => models::OperationStatus::Failed,
            OperationStatus::Cancelled => models::OperationStatus::Cancelled,
        }
    }
}

impl Wire for EntryFailure {
    type Model = models::OperationFailure;

    fn wire(&self) -> Self::Model {
        let (kind, message) = ApiError::failure(&self.cause);
        let mut failure = models::OperationFailure::new(self.path.clone(), kind);
        failure.message = message;
        failure
    }
}

impl Wire for OperationState {
    type Model = models::Operation;

    fn wire(&self) -> Self::Model {
        let mut operation = models::Operation::new(
            self.id.clone(),
            self.kind.wire(),
            self.status.wire(),
            self.library_id.clone(),
            self.processed_count,
            self.skipped_count,
            self.failed_entries.iter().map(Wire::wire).collect(),
            self.created_at,
        );
        operation.destination_library_id = self.destination_library_id.clone();
        operation.result_entries = self.result_entries.as_ref().map(|entries| entries.iter().map(Wire::wire).collect());
        operation.finished_at = self.finished_at.map(Nullable::Present);
        operation
    }
}

impl Wire for ChildProbe {
    type Model = models::FolderChildrenProbe;

    fn wire(&self) -> Self::Model {
        let mut probe = models::FolderChildrenProbe::new(self.max_age_ms, self.has_children.map(Nullable::Present).unwrap_or(Nullable::Null));
        probe.source_version = self.source_version.clone();
        probe
    }
}

impl Wire for LibraryConfig {
    type Model = models::Library;

    /// host の path は API に出さず、id、名前、readonly だけを写す。
    fn wire(&self) -> Self::Model {
        models::Library::new(self.id.clone(), self.name.clone(), self.readonly)
    }
}
