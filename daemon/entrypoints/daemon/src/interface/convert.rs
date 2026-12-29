//! The requests of the contract as the plain values that use cases take.
//!
//! Omitted and explicit values stay apart wherever the use cases tell them apart.
use omnius_pxna_engine::{
    model::EntryView,
    service::{
        library::mutation::{DeleteRequest, EntryRef, TransferDestination, TransferRequest},
        listing::{FilterRequest, ListRequest, ListRequestOptions, MonthsRequest, PageKind, PageRequest, Place, ScopeLocation, ScopeRequest},
        storage::ConflictPolicy,
        upload::UploadRequest,
    },
};
use omnius_pxna_interface::models;

pub struct FromWire;

impl FromWire {
    pub fn view(view: Option<models::EntryView>) -> Option<EntryView> {
        view.map(|view| match view {
            models::EntryView::Folder => EntryView::Folder,
            models::EntryView::File => EntryView::File,
        })
    }

    /// The policy of a copy, a move or an upload, which defaults to `fail`.
    pub fn conflict(policy: Option<models::ConflictPolicy>) -> ConflictPolicy {
        match policy.unwrap_or(models::ConflictPolicy::Fail) {
            models::ConflictPolicy::Fail => ConflictPolicy::Fail,
            models::ConflictPolicy::Skip => ConflictPolicy::Skip,
            models::ConflictPolicy::Overwrite => ConflictPolicy::Overwrite,
            models::ConflictPolicy::Rename => ConflictPolicy::Rename,
        }
    }

    /// The policy of a write to an exact path, which has no `rename`.
    pub fn write_conflict(policy: Option<models::WriteConflictPolicy>) -> ConflictPolicy {
        match policy.unwrap_or(models::WriteConflictPolicy::Fail) {
            models::WriteConflictPolicy::Fail => ConflictPolicy::Fail,
            models::WriteConflictPolicy::Skip => ConflictPolicy::Skip,
            models::WriteConflictPolicy::Overwrite => ConflictPolicy::Overwrite,
        }
    }

    pub fn place(place: &models::LibraryPath) -> Place {
        Place::new(place.library_id.clone(), place.path.clone())
    }

    pub fn places(places: &[models::LibraryPath]) -> Vec<Place> {
        places.iter().map(Self::place).collect()
    }

    pub fn location(location: &ScopeLocation) -> models::LibraryPath {
        Self::path(&location.to_response())
    }

    pub fn path(place: &Place) -> models::LibraryPath {
        models::LibraryPath::new(place.library_id.clone(), place.path.clone())
    }

    pub fn scope(scope: &models::EntryScope) -> ScopeRequest {
        ScopeRequest {
            locations: Self::places(&scope.locations),
            exclude_patterns: scope.exclude_patterns.clone(),
            recursive: scope.recursive,
            inside_archives: scope.inside_archives,
        }
    }

    pub fn filter(filter: &models::EntryFilter) -> FilterRequest {
        FilterRequest {
            query: filter.query.clone(),
            rating: filter.rating.clone(),
            tags: filter.tags.as_ref().map(|tags| tags.iter().map(|tag| tag.0.clone()).collect()),
            kinds: filter.kinds.clone(),
        }
    }

    pub fn page(page: &models::EntryPageRequest) -> PageRequest {
        PageRequest {
            kind: match page.kind {
                models::EntryPageKind::Offset => PageKind::Offset,
                models::EntryPageKind::Cursor => PageKind::Cursor,
            },
            limit: page.limit,
            offset: page.offset,
            locate: page.locate.as_ref().map(Self::place),
            after: page.after.clone(),
            before: page.before.clone(),
            month: page.month.clone(),
            around: page.around.as_ref().map(Self::place),
        }
    }

    pub fn list(request: &models::EntryListRequest) -> ListRequest {
        ListRequest {
            scope: Self::scope(&request.scope),
            filter: request.filter.as_ref().map(Self::filter),
            options: request.options.as_ref().map(|options| ListRequestOptions {
                folders_first: options.folders_first,
                include_hidden: options.include_hidden,
                fields: options.fields.clone(),
            }),
            sort: request.sort.clone(),
            order: request.order.clone(),
            page: request.page.as_ref().map(Self::page),
        }
    }

    pub fn months(request: &models::EntryMonthsRequest) -> MonthsRequest {
        MonthsRequest {
            scope: Self::scope(&request.scope),
            filter: request.filter.as_ref().map(Self::filter),
        }
    }

    fn entry_ref(entry: &models::EntryRef) -> EntryRef {
        EntryRef {
            library_id: entry.library_id.clone(),
            path: entry.path.clone(),
            view: Self::view(entry.view),
        }
    }

    pub fn transfer(request: &models::EntryTransferRequest) -> TransferRequest {
        TransferRequest {
            sources: request.sources.iter().map(Self::entry_ref).collect(),
            destination: TransferDestination {
                library_id: request.destination.library_id.clone(),
                path: request.destination.path.clone(),
                folder_path: request.destination.folder_path.clone(),
            },
            conflict: Self::conflict(request.conflict),
        }
    }

    pub fn delete(request: &models::EntryDeleteRequest) -> DeleteRequest {
        DeleteRequest {
            targets: request.targets.iter().map(Self::entry_ref).collect(),
            recursive: request.recursive.unwrap_or(false),
        }
    }

    pub fn upload(request: &models::UploadCreateRequest) -> UploadRequest {
        UploadRequest {
            path: request.path.clone(),
            size: request.size,
            conflict: Self::conflict(request.conflict),
        }
    }
}
