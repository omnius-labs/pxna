mod auth;
mod database;
mod engine;
mod library;
mod listing;
mod media;
mod preferences;
mod rating_tags;
mod shelves;
mod storage;
mod thumbnail;
mod timeline;
mod upload;
mod video;
mod work;

pub(crate) use library::mutation;
pub(crate) use library::mutation::{
    LibraryChangeDispatcher, ListingObserver, RATING_TAG_OBSERVER, RatingTagObserver, SHELF_OBSERVER, ShelfObserver, ThumbnailObserver, TimelineObserver,
};
pub(crate) use listing::ListingSnapshots;
pub(crate) use media::{ImageInspector, MediaTools};
pub(crate) use storage::{
    ArchiveRuntime, ChildProbeVersion, EntryCacheKey, FileStorageArchive, LocalStorageDriver, MaterializedFile, NestedFsEntry, NestedFsEntrySummary, Publish, SourceFingerprint,
    StagingFile, StorageService,
};
pub(crate) use timeline::ScanResources;

pub use auth::AuthService;
#[cfg(any(test, feature = "test-support"))]
pub use database::DatabaseBootstrap;
pub use engine::{Engine, EngineConfig};
pub use library::{
    ByteRange, ChildProbe, ChildProbeCache, DeleteRequest, EntryRef, FileContent, LibraryBrowser, LibraryConfig, LibraryMutationService, LibraryRelativePath, PreparedDelete,
    PreparedTransfer, ReadRange, TransferDestination, TransferRequest, TreeWalker, WalkControl, WalkFailure, WalkListener, WalkOutcome,
};
#[cfg(any(test, feature = "test-support"))]
pub use listing::NameIndex;
pub use listing::{
    EntryDetail, EntryKind, EntryKinds, FilterRequest, ListOptions, ListRequest, ListRequestOptions, ListSort, ListingConfig, MAX_EXCLUDE_PATTERNS, MAX_LOCATIONS, MarkSelection,
    MonthsRequest, PageKind, PageRequest, Place, Scope, ScopeEntry, ScopeListing, ScopeLocation, ScopeRequest, SummaryOptions, SummaryPage,
};
#[cfg(any(test, feature = "test-support"))]
pub use listing::{FolderPage, FolderQuery};
pub use media::{ImageExif, ImageInfo, MediaInfo, MediaInfoService, VideoInfo};
pub use preferences::PreferencesService;
pub use rating_tags::{RatingTagRead, RatingTagService};
pub use shelves::ShelfService;
pub use storage::{ArchiveIdentity, ArchiveOptions, ConflictPolicy, ResolvedStoragePath, ZipLegacyEncoding};
pub use thumbnail::{MediaKind, MediaOptions, Thumbnail, ThumbnailGenerator, ThumbnailOptions, ThumbnailRequest, ThumbnailVariant};
#[cfg(any(test, feature = "test-support"))]
pub use timeline::TimelinePage;
pub use timeline::{DateRuleConfig, ScanHandle, ScopeTimeline, ScopeTimelinePage, TimelineAnchor, TimelineConfig, TimelineCursor, TimelineIndex, TimelineService, TimelineStatus};
pub use upload::{UploadRequest, UploadService, UploadState, UploadStatus};
pub use video::{SegmentReader, VideoOptions, VideoService, VideoSessionInfo};
pub use work::{WorkBudget, WorkClass, WorkKind, WorkOccupancy, WorkOptions, WorkPermit, WorkPoolLimits, WorkPools, WorkPriorityPool, WorkProbe, WorkScheduler};
