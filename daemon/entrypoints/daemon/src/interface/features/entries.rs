use std::collections::HashMap;

use async_trait::async_trait;
use axum::body::Bytes;
use axum_extra::extract::CookieJar;
use headers::Host;
use http::Method;

use omnius_core_base::error::OmniError as _;
use omnius_pxna_engine::service::storage::ConflictPolicy;
use omnius_pxna_engine::service::{
    library::ReadRange,
    listing::{ListOptions, ListRequest, MarkSelection, PageKind, PageRequest, Place, Scope, ScopeEntry, ScopeListing, ScopeLocation, SummaryOptions},
    timeline::{ScopeTimeline, ScopeTimelinePage, TimelineAnchor, TimelineCursor, TimelineDate},
};
use omnius_pxna_interface::{apis, models, types::ByteArray};

use crate::{
    error::{Error, ErrorKind},
    interface::error::{ApiError, ApiStatus},
    interface::{ApiServer, binary_body::BinaryBody, convert::FromWire, session::Claims, wire::Wire},
};

mod commands;
mod content;

pub use content::*;

#[allow(unused_variables)]
#[async_trait]
impl apis::entries::Entries for ApiServer {
    type Claims = Claims;

    async fn get_entry_metadata(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::GetEntryMetadataPathParams,
        query_params: &models::GetEntryMetadataQueryParams,
    ) -> std::result::Result<apis::entries::GetEntryMetadataResponse, ()> {
        Ok(
            match self
                .state
                .library
                .get_entry(&path_params.library_id, &query_params.path, FromWire::view(query_params.view))
                .await
            {
                Ok(entry) => apis::entries::GetEntryMetadataResponse::Status200_TheEntry(models::EntryResponse::new(entry.wire())),
                Err(error) => ApiError::from(error).into(),
            },
        )
    }

    async fn read_file_content(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        header_params: &models::ReadFileContentHeaderParams,
        path_params: &models::ReadFileContentPathParams,
        query_params: &models::ReadFileContentQueryParams,
    ) -> std::result::Result<apis::entries::ReadFileContentResponse, ()> {
        let content = async {
            let range = ReadRange::parse(header_params.range.as_deref(), query_params.offset, query_params.limit)?;
            self.state.library.read_file_content(&path_params.library_id, &query_params.path, &range).await
        }
        .await;
        Ok(match content {
            Ok(content) => {
                let content_length = Some(content.bytes.len() as u64);
                let accept_ranges = Some("bytes".to_string());
                match content.content_range() {
                    Some(content_range) => apis::entries::ReadFileContentResponse::Status206_PartialFileBytes {
                        body: ByteArray(content.bytes),
                        accept_ranges,
                        content_range: Some(content_range),
                        content_length,
                        e_tag: None,
                    },
                    None => apis::entries::ReadFileContentResponse::Status200_FullOrRequestedFileBytes {
                        body: ByteArray(content.bytes),
                        accept_ranges,
                        content_length,
                        e_tag: None,
                    },
                }
            }
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn write_file_content(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::WriteFileContentPathParams,
        query_params: &models::WriteFileContentQueryParams,
        body: &Bytes,
    ) -> std::result::Result<apis::entries::WriteFileContentResponse, ()> {
        if body.len() > BinaryBody::MAX_BYTES {
            return Ok(ApiError::from(Error::new(ErrorKind::PayloadTooLarge)).into());
        }
        Ok(
            match self
                .state
                .mutation
                .write(&path_params.library_id, &query_params.path, body, FromWire::write_conflict(query_params.conflict))
                .await
            {
                Ok(file) => apis::entries::WriteFileContentResponse::Status201_FileWritten(models::EntryResponse::new(file.wire())),
                Err(error) => ApiError::from(error).into(),
            },
        )
    }

    async fn create_file(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::CreateFilePathParams,
        query_params: &models::CreateFileQueryParams,
        body: &Bytes,
    ) -> std::result::Result<apis::entries::CreateFileResponse, ()> {
        if body.len() > BinaryBody::MAX_BYTES {
            return Ok(ApiError::from(Error::new(ErrorKind::PayloadTooLarge)).into());
        }
        Ok(
            match self.state.mutation.write(&path_params.library_id, &query_params.path, body, ConflictPolicy::Rename).await {
                Ok(entry) => apis::entries::CreateFileResponse::Status201_FileCreated(models::EntryResponse::new(entry.wire())),
                Err(error) => ApiError::from(error).into(),
            },
        )
    }

    async fn create_folder(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::CreateFolderPathParams,
        body: &models::CreateFolderRequest,
    ) -> std::result::Result<apis::entries::CreateFolderResponse, ()> {
        Ok(
            match self
                .state
                .mutation
                .create_folder(&path_params.library_id, &body.path, body.create_parents.unwrap_or(false))
                .await
            {
                Ok(file) => apis::entries::CreateFolderResponse::Status201_FolderCreated(models::EntryResponse::new(file.wire())),
                Err(error) => ApiError::from(error).into(),
            },
        )
    }

    async fn probe_folder_children(
        &self,
        _method: &Method,
        _host: &Host,
        _cookies: &CookieJar,
        _claims: &Self::Claims,
        path: &models::ProbeFolderChildrenPathParams,
        query: &models::ProbeFolderChildrenQueryParams,
    ) -> std::result::Result<apis::entries::ProbeFolderChildrenResponse, ()> {
        Ok(
            match self
                .state
                .library
                .probe_folder_children(&path.library_id, &query.path, query.include_hidden.unwrap_or(false))
                .await
            {
                Ok(result) => apis::entries::ProbeFolderChildrenResponse::Status200_True(result.wire()),
                Err(error) => ApiError::from(error).into(),
            },
        )
    }

    async fn list_entries(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        body: &models::EntryListRequest,
    ) -> std::result::Result<apis::entries::ListEntriesResponse, ()> {
        let request = FromWire::list(body);
        let body = &request;
        let listing = async {
            if Self::summary(body)? {
                return self.list_summary(body).await;
            }
            let options = ListOptions::from_entries(body)?;
            let scope = Scope::from_request(&body.scope, &self.state.conf.libraries)?;
            let anchor = Self::timeline_anchor(body, &options)?;
            let selections = self.select(&options, &scope, &claims.user.id).await?;
            if let Some(anchor) = anchor {
                let page = ScopeTimeline::new(&self.state.library, &self.state.timeline)
                    .page(&scope, &selections, &options, &anchor, options.limit())
                    .await?;
                return Ok::<_, Error>(page.wire());
            }
            let listing = match body.page.as_ref().and_then(|page| page.locate.as_ref()) {
                Some(locate) => {
                    if body.page.as_ref().is_some_and(|page| page.offset.is_some()) {
                        return Err(Error::new(ErrorKind::InvalidInput).with_public_message("locate and offset cannot be given together"));
                    }
                    let entry = ScopeLocation::from_request(locate)?;
                    self.state
                        .library
                        .list_entries_located(&scope, &selections, &options, entry.library_id(), &entry.path().absolute())
                        .await?
                }
                None => self.state.library.list_entries(&scope, &selections, &options).await?,
            };
            Ok(listing.wire())
        }
        .await;
        Ok(match listing {
            Ok(listing) => apis::entries::ListEntriesResponse::Status200_TheEntriesOfTheScope(listing),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn list_entry_metadata(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        body: &models::EntryMetadataRequest,
    ) -> std::result::Result<apis::entries::ListEntryMetadataResponse, ()> {
        Ok(match self.entry_metadata(&FromWire::places(&body.places)).await {
            Ok(items) => apis::entries::ListEntryMetadataResponse::Status200_ExactlyOneEntryOrErrorKindPerPlace(models::EntryMetadataList::new(items)),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn list_entry_months(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        body: &models::EntryMonthsRequest,
    ) -> std::result::Result<apis::entries::ListEntryMonthsResponse, ()> {
        let request = FromWire::months(body);
        let body = &request;
        let months = async {
            let options = ListOptions::from_entry_months(body)?;
            let scope = Scope::from_request(&body.scope, &self.state.conf.libraries)?;
            let selections = self.select(&options, &scope, &claims.user.id).await?;
            ScopeTimeline::new(&self.state.library, &self.state.timeline).months(&scope, &selections, &options).await
        }
        .await;
        Ok(match months {
            Ok(months) => {
                let months = months.into_iter().map(|(month, count)| models::TimelineMonth::new(month, count)).collect();
                apis::entries::ListEntryMonthsResponse::Status200_EntryCountsPerMonth(models::TimelineMonths::new(months))
            }
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn copy_entries(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        body: &models::EntryTransferRequest,
    ) -> std::result::Result<apis::entries::CopyEntriesResponse, ()> {
        Ok(match self.state.operations.copy(&FromWire::transfer(body)).await {
            Ok(operation) => apis::entries::CopyEntriesResponse::Status202_TheOperation(models::OperationResponse::new(operation.wire())),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn move_entries(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        body: &models::EntryTransferRequest,
    ) -> std::result::Result<apis::entries::MoveEntriesResponse, ()> {
        Ok(match self.state.operations.move_entries(&FromWire::transfer(body)).await {
            Ok(operation) => apis::entries::MoveEntriesResponse::Status202_TheOperation(models::OperationResponse::new(operation.wire())),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn delete_entries(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        body: &models::EntryDeleteRequest,
    ) -> std::result::Result<apis::entries::DeleteEntriesResponse, ()> {
        Ok(match self.state.operations.delete_entries(&FromWire::delete(body)).await {
            Ok(operation) => apis::entries::DeleteEntriesResponse::Status202_TheOperation(models::OperationResponse::new(operation.wire())),
            Err(error) => ApiError::from(error).into(),
        })
    }
}

impl ApiServer {
    /// Whether the request asks for the summary of direct children rather than the Entries.
    fn summary(request: &ListRequest) -> crate::result::Result<bool> {
        match request.options.as_ref().and_then(|options| options.fields.as_deref()) {
            None | Some("full") => Ok(false),
            Some("summary") => Ok(true),
            Some(other) => Err(Error::new(ErrorKind::InvalidInput).with_public_message(format!("unknown fields: {other}"))),
        }
    }

    /// The summary of the direct children of the one location, as an Entry page of `summaries` cut by `offset` or at `locate`.
    async fn list_summary(&self, request: &ListRequest) -> crate::result::Result<models::EntryPage> {
        let options = SummaryOptions::from_entries(request, &self.state.conf.libraries)?;
        if request.page.as_ref().is_some_and(|page| page.locate.is_some() && page.offset.is_some()) {
            return Err(Error::new(ErrorKind::InvalidInput).with_public_message("locate and offset cannot be given together"));
        }
        if options.location_excluded() {
            // An excluded location adds nothing and is not missing, so the summary is empty without resolving it.
            if request.page.as_ref().and_then(|page| page.locate.as_ref()).is_some() {
                return Err(Error::new(ErrorKind::NotFound).with_public_message("entry not found in the listing"));
            }
            let mut info = models::EntryPageInfo::new(models::EntryPageKind::Offset);
            info.offset = Some(request.page.as_ref().and_then(|page| page.offset).unwrap_or(0));
            info.total_count = Some(0);
            info.snapshot = Some("excluded".to_string());
            let mut response = models::EntryPage::new(info, models::EntryWarnings::new(vec![], vec![], vec![]));
            response.summaries = Some(Vec::new());
            return Ok(response);
        }
        let location = ScopeLocation::from_request(&request.scope.locations[0])?;
        let library_id = location.library_id();
        let path = location.path().absolute();
        let page = match request.page.as_ref().and_then(|page| page.locate.as_ref()) {
            Some(locate) => {
                if request.page.as_ref().is_some_and(|page| page.offset.is_some()) {
                    return Err(Error::new(ErrorKind::InvalidInput).with_public_message("locate and offset cannot be given together"));
                }
                let entry = ScopeLocation::from_request(locate)?;
                if entry.library_id() != library_id {
                    return Err(Error::new(ErrorKind::NotFound).with_public_message("the entry is not in the listing"));
                }
                self.state
                    .library
                    .list_folder_summaries_located(library_id, &path, &options, &entry.path().absolute())
                    .await?
            }
            None => self.state.library.list_folder_summaries(library_id, &path, &options).await?,
        };
        let mut info = models::EntryPageInfo::new(models::EntryPageKind::Offset);
        info.offset = Some(page.offset);
        info.total_count = Some(page.total_count);
        info.snapshot = Some(page.snapshot);
        let mut response = models::EntryPage::new(info, models::EntryWarnings::new(vec![], vec![], vec![]));
        response.summaries = Some(
            page.entries
                .into_iter()
                .map(|summary| models::ScopedEntrySummary::new(library_id.to_string(), summary.wire()))
                .collect(),
        );
        Ok(response)
    }

    /// One result per place, in the order given. The places of a Library are read together; a Library that does not exist fails only its places.
    async fn entry_metadata(&self, places: &[Place]) -> crate::result::Result<Vec<models::EntryMetadataResult>> {
        let mut libraries: Vec<(&str, Vec<usize>)> = Vec::new();
        for (index, place) in places.iter().enumerate() {
            match libraries.iter_mut().find(|(id, _)| *id == place.library_id) {
                Some((_, indices)) => indices.push(index),
                None => libraries.push((&place.library_id, vec![index])),
            }
        }
        let mut results: Vec<Option<models::EntryMetadataResult>> = vec![None; places.len()];
        for (library_id, indices) in libraries {
            let paths = indices.iter().map(|&index| places[index].path.clone()).collect::<Vec<_>>();
            match self.state.library.entry_details(library_id, &paths).await {
                Ok(details) => {
                    for (index, detail) in indices.into_iter().zip(details) {
                        let mut result = models::EntryMetadataResult::new(library_id.to_string(), detail.path);
                        result.detail = detail.detail.as_ref().map(Wire::wire);
                        result.error = detail.error.as_deref().map(ApiError::code);
                        results[index] = Some(result);
                    }
                }
                Err(error) if *error.kind() == ErrorKind::NotFound => {
                    for index in indices {
                        let mut result = models::EntryMetadataResult::new(library_id.to_string(), places[index].path.clone());
                        result.error = Some(ApiError::code(&error));
                        results[index] = Some(result);
                    }
                }
                Err(error) => return Err(error),
            }
        }
        Ok(results.into_iter().flatten().collect())
    }

    /// Where a page in timeline-date order starts, or none when the listing is cut from snapshots.
    ///
    /// At most one of `after`, `before`, `month`, and `around` is given, only with `sort` of `timeline_date`, and `locate` is not accepted with it.
    fn timeline_anchor(request: &ListRequest, options: &ListOptions) -> crate::result::Result<Option<TimelineAnchor>> {
        let empty = PageRequest::new(PageKind::Cursor);
        let request = request.page.as_ref().unwrap_or(&empty);
        let given = [request.after.is_some(), request.before.is_some(), request.month.is_some(), request.around.is_some()];
        if given.iter().filter(|given| **given).count() > 1 {
            return Err(Error::new(ErrorKind::InvalidInput).with_public_message("at most one of after, before, month and around can be given"));
        }
        if !options.is_timeline() {
            if given.contains(&true) {
                return Err(Error::new(ErrorKind::InvalidInput).with_public_message("after, before, month and around can be given only with sort=timeline_date"));
            }
            return Ok(None);
        }
        if request.locate.is_some() {
            return Err(Error::new(ErrorKind::InvalidInput).with_public_message("locate cannot be given with sort=timeline_date"));
        }
        Ok(Some(if let Some(after) = &request.after {
            TimelineAnchor::After(TimelineCursor::parse(after)?)
        } else if let Some(before) = &request.before {
            TimelineAnchor::Before(TimelineCursor::parse(before)?)
        } else if let Some(month) = &request.month {
            TimelineDate::month_end(month)?;
            TimelineAnchor::Month(month.clone())
        } else if let Some(around) = &request.around {
            let entry = ScopeLocation::from_request(around)?;
            TimelineAnchor::Around {
                library: entry.library_id().to_string(),
                path: entry.path().absolute(),
            }
        } else {
            TimelineAnchor::Newest
        }))
    }

    /// What the rating and tag conditions of the Filter come to for the user in each Library that the Scope names and that exists.
    async fn select(&self, options: &ListOptions, scope: &Scope, user_id: &str) -> crate::result::Result<HashMap<String, MarkSelection>> {
        let mut selections = HashMap::new();
        if !options.marks().is_active() {
            return Ok(selections);
        }
        for location in scope.locations() {
            let library_id = location.library_id();
            if selections.contains_key(library_id) || self.state.library.get_library(library_id).is_err() {
                continue;
            }
            selections.insert(library_id.to_string(), options.marks().select(&self.state.rating_tags, user_id, library_id).await?);
        }
        Ok(selections)
    }
}

impl Wire for ScopeListing {
    type Model = models::EntryPage;

    fn wire(&self) -> Self::Model {
        let listing = self;
        let mut info = models::EntryPageInfo::new(models::EntryPageKind::Offset);
        info.offset = Some(listing.offset);
        info.total_count = Some(listing.total_count);
        info.snapshot = Some(listing.snapshot.clone());
        let warnings = models::EntryWarnings::new(
            listing.cut_off_locations.iter().map(FromWire::location).collect(),
            listing.walked_locations.iter().map(FromWire::location).collect(),
            listing.missing_locations.iter().map(FromWire::location).collect(),
        );
        let mut response = models::EntryPage::new(info, warnings);
        response.items = Some(listing.entries.iter().map(Wire::wire).collect());
        response
    }
}

impl Wire for ScopeTimelinePage {
    type Model = models::EntryPage;

    fn wire(&self) -> Self::Model {
        let page = self;
        let items = page
            .entries
            .iter()
            .map(|found| {
                let mut scoped = models::ScopedEntry::new(found.library.clone(), found.entry.wire());
                scoped.timeline_date = Some(found.date.text());
                scoped.timeline_date_source = Some(found.date.source.as_str().to_string());
                scoped
            })
            .collect();
        let mut info = models::EntryPageInfo::new(models::EntryPageKind::Cursor);
        info.previous = page.previous.as_ref().map(|cursor| cursor.encode());
        info.next = page.next.as_ref().map(|cursor| cursor.encode());
        let warnings = models::EntryWarnings::new(
            page.cut_off_locations.iter().map(FromWire::location).collect(),
            page.walked_locations.iter().map(FromWire::location).collect(),
            page.missing_locations.iter().map(FromWire::location).collect(),
        );
        let mut response = models::EntryPage::new(info, warnings);
        response.items = Some(items);
        response
    }
}

impl Wire for ScopeEntry {
    type Model = models::ScopedEntry;

    fn wire(&self) -> Self::Model {
        models::ScopedEntry::new(self.library_id.clone(), self.entry.wire())
    }
}

impl From<ApiError> for apis::entries::ListEntryMonthsResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::GatewayTimeout => Self::Status504_ExtractionOrThumbnailGenerationTimedOut(error.body),
            ApiStatus::Conflict
            | ApiStatus::RangeNotSatisfiable
            | ApiStatus::PayloadTooLarge
            | ApiStatus::InsufficientStorage
            | ApiStatus::Gone
            | ApiStatus::InternalServerError => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::entries::ListEntryMetadataResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::entries::ListEntriesResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::GatewayTimeout => Self::Status504_ExtractionOrThumbnailGenerationTimedOut(error.body),
            ApiStatus::Conflict
            | ApiStatus::RangeNotSatisfiable
            | ApiStatus::PayloadTooLarge
            | ApiStatus::InsufficientStorage
            | ApiStatus::Gone
            | ApiStatus::InternalServerError => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::entries::GetEntryMetadataResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::Conflict => Self::Status409_TheRequestConflictsWithTheCurrentStateOfTheTarget(error.body),
            ApiStatus::GatewayTimeout => Self::Status504_ExtractionOrThumbnailGenerationTimedOut(error.body),
            ApiStatus::RangeNotSatisfiable | ApiStatus::PayloadTooLarge | ApiStatus::InsufficientStorage | ApiStatus::Gone | ApiStatus::InternalServerError => {
                Self::Status500_InternalServerError(error.body)
            }
        }
    }
}

impl From<ApiError> for apis::entries::ReadFileContentResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::Conflict => Self::Status409_TheRequestConflictsWithTheCurrentStateOfTheTarget(error.body),
            ApiStatus::RangeNotSatisfiable => Self::Status416_RequestedByteRangeCannotBeSatisfied(error.body),
            ApiStatus::GatewayTimeout => Self::Status504_ExtractionOrThumbnailGenerationTimedOut(error.body),
            ApiStatus::PayloadTooLarge | ApiStatus::InsufficientStorage | ApiStatus::Gone | ApiStatus::InternalServerError => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::entries::WriteFileContentResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::Conflict => Self::Status409_TheRequestConflictsWithTheCurrentStateOfTheTarget(error.body),
            ApiStatus::PayloadTooLarge => Self::Status413_TheRequestBodyExceedsTheOne(error.body),
            ApiStatus::InsufficientStorage => Self::Status507_TheDaemonDoesNotHaveEnoughDiskSpace(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::entries::CreateFileResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::Conflict => Self::Status409_TheRequestConflictsWithTheCurrentStateOfTheTarget(error.body),
            ApiStatus::PayloadTooLarge => Self::Status413_TheRequestBodyExceedsTheOne(error.body),
            ApiStatus::InsufficientStorage => Self::Status507_TheDaemonDoesNotHaveEnoughDiskSpace(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::entries::CreateFolderResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::Conflict => Self::Status409_TheRequestConflictsWithTheCurrentStateOfTheTarget(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::entries::ProbeFolderChildrenResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use http::StatusCode;
    use serde_json::{Value, json};
    use testresult::TestResult;

    use omnius_pxna_engine::service::{listing::ListingConfig, storage::ArchiveOptions};

    use crate::interface::test_support::*;

    const ENTRIES: &str = "/api/v1/entries";

    /// The test Libraries are `photos`, whose root holds the folder `photos` with `a.7z`, `outer.7z`, and `notes.txt`, and `videos`, which is empty.
    struct Client {
        fixture: Fixture,
        router: axum::Router,
        token: String,
    }

    impl Client {
        async fn new() -> TestResult<Self> {
            Self::with(fixture(ArchiveOptions::default()).await?).await
        }

        async fn with(fixture: Fixture) -> TestResult<Self> {
            let router = router(&fixture);
            let token = login(&router).await?;
            Ok(Self { fixture, router, token })
        }

        fn root(&self) -> &Path {
            self.fixture._dir.path()
        }

        async fn post(&self, uri: &str, body: &Value) -> TestResult<HttpResponse> {
            let headers = &[("authorization", self.token.as_str())];
            send(&self.router, http::Method::POST, uri, headers, Some(body.clone())).await
        }

        /// The response of `listEntries`, which has succeeded.
        async fn list(&self, body: Value) -> TestResult<Value> {
            let response = self.post(ENTRIES, &body).await?;
            assert_eq!(response.status, StatusCode::OK, "{body}: {}", response.body);
            Ok(response.body)
        }

        async fn rate(&self, library: &str, path: &str) -> TestResult {
            let uri = format!("/api/v1/libraries/{library}/entries/rating?path={path}");
            let headers = &[("authorization", self.token.as_str())];
            let response = send(&self.router, http::Method::PUT, &uri, headers, Some(json!({"rating": "good"}))).await?;
            assert_eq!(response.status, StatusCode::OK, "{}", response.body);
            Ok(())
        }
    }

    fn place(library_id: &str, path: &str) -> Value {
        json!({"libraryId": library_id, "path": path})
    }

    /// The Library and the path of every Entry of a page, as `library:path`.
    fn listed(body: &Value) -> TestResult<Vec<String>> {
        Ok(body["items"]
            .as_array()
            .ok_or("items is missing")?
            .iter()
            .map(|entry| {
                format!(
                    "{}:{}",
                    entry["libraryId"].as_str().unwrap_or_default(),
                    entry["entry"]["path"].as_str().unwrap_or_default()
                )
            })
            .collect())
    }

    /// Writes a file under the fixture, with the folders above it.
    fn write(root: &Path, path: &[&str]) -> TestResult<std::path::PathBuf> {
        let file = path.iter().fold(root.to_path_buf(), |file, name| file.join(name));
        std::fs::create_dir_all(file.parent().ok_or("a path under a folder")?)?;
        std::fs::write(&file, b"x")?;
        Ok(file)
    }

    /// Writes a file whose modification time, which is its timeline date, is noon UTC on `date`, as `year-month-day`.
    fn write_dated(root: &Path, path: &[&str], date: (i16, i8, i8)) -> TestResult {
        let file = write(root, path)?;
        let time = jiff::civil::date(date.0, date.1, date.2)
            .at(12, 0, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)?
            .timestamp();
        std::fs::File::options().write(true).open(file)?.set_modified(std::time::SystemTime::try_from(time)?)?;
        Ok(())
    }

    #[tokio::test]
    async fn an_offset_page_answers_the_entries_of_every_library_in_the_order_asked() -> TestResult {
        let client = Client::new().await?;
        for path in [["library", "x", "a.png"], ["library", "x", "c.png"], ["videos", "x", "b.mp4"]] {
            write(client.root(), &path)?;
        }
        let body = |offset: u64| {
            json!({
                "scope": {"locations": [place("photos", "/x"), place("videos", "/x")], "recursive": true},
                "sort": "name",
                "order": "desc",
                "page": {"kind": "offset", "offset": offset, "limit": 2},
            })
        };

        let first = client.list(body(0)).await?;
        let second = client.list(body(2)).await?;
        assert_eq!(listed(&first)?, ["photos:/x/c.png", "videos:/x/b.mp4"]);
        assert_eq!(listed(&second)?, ["photos:/x/a.png"]);
        assert_eq!(
            (&second["page"]["kind"], &second["page"]["offset"], &second["page"]["totalCount"]),
            (&json!("offset"), &json!(2), &json!(3))
        );
        assert!(first["page"]["snapshot"].is_string());
        assert_eq!(first["page"]["snapshot"], second["page"]["snapshot"]);
        for field in ["cutOffLocations", "walkedLocations", "missingLocations"] {
            assert_eq!(first["warnings"][field], json!([]), "{field}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn the_warnings_name_each_kind_of_location_in_its_own_list() -> TestResult {
        let listing = ListingConfig {
            recursive_max_entries: 3,
            ..Default::default()
        };
        let clock = std::sync::Arc::new(omnius_core_base::clock::ClockUtc);
        let client = Client::with(fixture_with_listing(ArchiveOptions::default(), None, clock, Default::default(), listing).await?).await?;
        for number in 0..6 {
            write(client.root(), &["library", "big", &format!("sun-{number}.png")])?;
        }
        write(client.root(), &["videos", "sun.mp4"])?;

        let body = client
            .list(json!({
                "scope": {"locations": [place("photos", "/big"), place("videos", "/"), place("photos", "/gone/"), place("nolibrary", "/")], "recursive": true},
                "filter": {"query": "sun"},
            }))
            .await?;
        assert_eq!(body["page"]["totalCount"], 4);
        assert_eq!(body["warnings"]["cutOffLocations"], json!([place("photos", "/big")]));
        assert_eq!(body["warnings"]["walkedLocations"], json!([place("photos", "/big"), place("videos", "/")]));
        assert_eq!(
            body["warnings"]["missingLocations"],
            json!([place("photos", "/gone/"), place("nolibrary", "/")]),
            "as given"
        );
        Ok(())
    }

    #[tokio::test]
    async fn locate_answers_the_page_that_holds_the_entry() -> TestResult {
        let client = Client::new().await?;
        for name in ["a.png", "b.png", "c.png"] {
            write(client.root(), &["library", "x", name])?;
        }
        let body = |page: Value| json!({"scope": {"locations": [place("photos", "/x")]}, "page": page});

        let located = client.list(body(json!({"kind": "offset", "limit": 2, "locate": place("photos", "/x/c.png")}))).await?;
        assert_eq!(located["page"]["offset"], 2);
        assert_eq!(listed(&located)?, ["photos:/x/c.png"]);
        for (page, status) in [
            (json!({"kind": "offset", "locate": place("photos", "/x/none.png")}), StatusCode::NOT_FOUND),
            (json!({"kind": "offset", "offset": 0, "locate": place("photos", "/x/c.png")}), StatusCode::BAD_REQUEST),
        ] {
            let response = client.post(ENTRIES, &body(page.clone())).await?;
            assert_eq!(response.status, status, "{page}: {}", response.body);
        }
        Ok(())
    }

    #[tokio::test]
    async fn the_choices_of_the_scope_and_the_filter_reach_the_listing() -> TestResult {
        let client = Client::new().await?;
        for path in [["x", "a.txt"].as_slice(), &["x", "sub", "deep.png"], &["x", "sub", ".dot.png"]] {
            write(&client.root().join("library"), path)?;
        }
        std::fs::copy(
            client.root().join("library").join("photos").join("a.7z"),
            client.root().join("library").join("x").join("pack.7z"),
        )?;
        let body = |scope: Value, filter: Value, options: Value| json!({"scope": scope, "filter": filter, "options": options, "sort": "name"});
        let under_x = |recursive: bool, inside: bool| json!({"locations": [place("photos", "/x")], "recursive": recursive, "insideArchives": inside});

        let direct = client.list(body(under_x(false, false), json!({}), json!({}))).await?;
        assert_eq!(listed(&direct)?, ["photos:/x/a.txt", "photos:/x/pack.7z", "photos:/x/sub"]);
        let archive_root = json!({"locations": [place("photos", "/x/pack.7z")]});
        let in_archive = client.list(body(archive_root, json!({}), json!({}))).await?;
        assert_eq!(listed(&in_archive)?, ["photos:/x/pack.7z/dir", "photos:/x/pack.7z/y.txt"]);
        assert_eq!(in_archive["items"][0]["entry"]["kind"], "folder", "{in_archive}");
        let hidden = client.list(body(under_x(true, false), json!({"kinds": ["image"]}), json!({"includeHidden": true}))).await?;
        assert_eq!(listed(&hidden)?, ["photos:/x/sub/.dot.png", "photos:/x/sub/deep.png"]);
        let folders_first = client.list(body(under_x(false, false), json!({}), json!({"foldersFirst": true}))).await?;
        assert_eq!(listed(&folders_first)?, ["photos:/x/pack.7z", "photos:/x/sub", "photos:/x/a.txt"]);
        aggregate(&client.router, &client.token, "photos").await?;
        let inside = client.list(body(under_x(true, true), json!({"query": "x.png"}), json!({}))).await?;
        assert_eq!(listed(&inside)?, ["photos:/x/pack.7z/dir/x.png"]);
        Ok(())
    }

    #[tokio::test]
    async fn rating_conditions_apply_in_each_library() -> TestResult {
        let client = Client::new().await?;
        for path in [
            ["library", "x", "a.png"],
            ["library", "x", "plain.png"],
            ["videos", "x", "b.png"],
            ["videos", "x", "plain.png"],
        ] {
            write(client.root(), &path)?;
        }
        client.rate("photos", "/x/a.png").await?;
        client.rate("videos", "/x/b.png").await?;
        aggregate(&client.router, &client.token, "photos").await?;
        aggregate(&client.router, &client.token, "videos").await?;
        let scope = json!({"locations": [place("photos", "/x"), place("videos", "/x"), place("nolibrary", "/")], "recursive": true});

        let good = client.list(json!({"scope": scope, "filter": {"rating": "good"}})).await?;
        assert_eq!(listed(&good)?, ["photos:/x/a.png", "videos:/x/b.png"]);
        let months = client.post(&format!("{ENTRIES}/months"), &json!({"scope": scope, "filter": {"rating": "good"}})).await?;
        assert_eq!(months.status, StatusCode::OK, "{}", months.body);
        let counted: u64 = months.body["months"].as_array().ok_or("months")?.iter().filter_map(|month| month["count"].as_u64()).sum();
        assert_eq!(counted, 2, "{}", months.body);
        Ok(())
    }

    #[tokio::test]
    async fn a_timeline_page_is_read_from_its_anchor() -> TestResult {
        let client = Client::new().await?;
        write_dated(client.root(), &["library", "x", "march.png"], (2024, 3, 15))?;
        write_dated(client.root(), &["videos", "x", "february.mp4"], (2024, 2, 15))?;
        write_dated(client.root(), &["library", "x", "january.png"], (2024, 1, 15))?;
        aggregate(&client.router, &client.token, "photos").await?;
        aggregate(&client.router, &client.token, "videos").await?;
        let body = |page: Value| {
            json!({
                "scope": {"locations": [place("photos", "/x"), place("videos", "/x")], "recursive": true},
                "sort": "timeline_date",
                "page": page,
            })
        };

        let newest = client.list(body(json!({"kind": "cursor", "limit": 1}))).await?;
        assert_eq!(listed(&newest)?, ["photos:/x/march.png"]);
        assert_eq!(newest["page"]["kind"], "cursor");
        assert!(newest["page"]["previous"].is_null() && newest["page"]["next"].is_string(), "{}", newest["page"]);
        for field in ["totalCount", "offset", "snapshot"] {
            assert!(newest["page"].get(field).is_none(), "{field}");
        }
        let first = &newest["items"][0];
        assert_eq!(
            (first["timelineDate"].as_str().map(|date| &date[..10]), first["timelineDateSource"].as_str()),
            (Some("2024-03-15"), Some("modified"))
        );

        let after = client.list(body(json!({"kind": "cursor", "limit": 1, "after": newest["page"]["next"]}))).await?;
        assert_eq!(listed(&after)?, ["videos:/x/february.mp4"]);
        assert!(after["page"]["previous"].is_string(), "{}", after["page"]);
        let before = client.list(body(json!({"kind": "cursor", "limit": 1, "before": after["page"]["previous"]}))).await?;
        assert_eq!(listed(&before)?, ["photos:/x/march.png"]);
        let month = client.list(body(json!({"kind": "cursor", "limit": 1, "month": "2024-01"}))).await?;
        assert_eq!(listed(&month)?, ["photos:/x/january.png"]);
        let around = client
            .list(body(json!({"kind": "cursor", "limit": 3, "around": place("videos", "/x/february.mp4")})))
            .await?;
        assert_eq!(listed(&around)?, ["photos:/x/march.png", "videos:/x/february.mp4", "photos:/x/january.png"]);
        let missing = client.post(ENTRIES, &body(json!({"kind": "cursor", "around": place("photos", "/x/none.png")}))).await?;
        assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.body);

        let months = client
            .post(&format!("{ENTRIES}/months"), &json!({"scope": body(json!({}))["scope"], "filter": {"kinds": ["image"]}}))
            .await?;
        assert_eq!(months.status, StatusCode::OK, "{}", months.body);
        assert_eq!(months.body["months"], json!([{"month": "2024-03", "count": 1}, {"month": "2024-01", "count": 1}]));
        Ok(())
    }

    #[tokio::test]
    async fn a_timeline_anchor_that_does_not_fit_the_listing_is_a_bad_request() -> TestResult {
        let client = Client::new().await?;
        let cursor = "2024-03-15T12:00:00photos/photos/p.png";
        let entry = place("photos", "/photos/p.png");

        for (sort, page) in [
            ("timeline_date", json!({"kind": "cursor", "after": cursor, "before": cursor})),
            ("timeline_date", json!({"kind": "cursor", "after": cursor, "month": "2024-02"})),
            ("timeline_date", json!({"kind": "cursor", "month": "2024-02", "around": entry})),
            ("timeline_date", json!({"kind": "cursor", "locate": entry})),
            ("timeline_date", json!({"kind": "cursor", "after": "nonsense"})),
            ("timeline_date", json!({"kind": "cursor", "before": "2024-03-15T12:00:00nolibrary"})),
            ("timeline_date", json!({"kind": "cursor", "month": "2024-13"})),
            ("timeline_date", json!({"kind": "cursor", "around": place("photos", "/..")})),
            ("name", json!({"kind": "offset", "after": cursor})),
            ("name", json!({"kind": "offset", "before": cursor})),
            ("name", json!({"kind": "offset", "month": "2024-02"})),
            ("name", json!({"kind": "offset", "around": entry})),
        ] {
            let body = json!({"scope": {"locations": [place("photos", "/")]}, "sort": sort, "page": page});
            let response = client.post(ENTRIES, &body).await?;
            assert_eq!(response.status, StatusCode::BAD_REQUEST, "{sort} {page}: {}", response.body);
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_request_that_a_listing_does_not_take_is_refused() -> TestResult {
        let client = Client::new().await?;
        let scope = json!({"locations": [place("photos", "/")]});

        // The engine refuses these, and the generated router the bodies of another shape.
        for body in [
            json!({"scope": scope, "sort": "bogus"}),
            json!({"scope": {"locations": []}}),
            json!({"scope": {"locations": [place("..", "/")]}}),
        ] {
            for uri in [ENTRIES.to_string(), format!("{ENTRIES}/months")] {
                if uri.ends_with("/months") && body.get("sort").is_some() {
                    continue;
                }
                let response = client.post(&uri, &body).await?;
                assert_eq!(response.status, StatusCode::BAD_REQUEST, "{uri} {body}: {}", response.body);
            }
        }
        for body in [json!({}), json!({"scope": {"locations": "photos"}})] {
            let response = client.post(ENTRIES, &body).await?;
            assert!(response.status.is_client_error(), "{body}: {}", response.status);
        }
        for uri in [ENTRIES.to_string(), format!("{ENTRIES}/months")] {
            let response = send(&client.router, http::Method::POST, &uri, &[], Some(json!({"scope": scope}))).await?;
            assert_eq!(response.status, StatusCode::UNAUTHORIZED, "{uri}");
        }
        Ok(())
    }

    /// A folder written just now is rescanned after the first listing; age it so that two requests share a snapshot.
    fn age(path: &Path) -> std::io::Result<()> {
        let modified = std::time::SystemTime::now() - std::time::Duration::from_secs(10);
        std::fs::set_times(path, std::fs::FileTimes::new().set_modified(modified))
    }

    #[tokio::test]
    async fn a_summary_answers_the_summaries_of_direct_children() -> TestResult {
        let client = Client::new().await?;
        for name in ["a.png", "b.png"] {
            write(client.root(), &["library", "shelf", name])?;
        }
        age(&client.root().join("library").join("shelf"))?;
        let body = |page: Value| json!({"scope": {"locations": [place("photos", "/shelf")]}, "options": {"fields": "summary"}, "page": page});

        let located = client.list(body(json!({"kind": "offset", "limit": 1, "locate": place("photos", "/shelf/b.png")}))).await?;
        assert!(located.get("items").is_none(), "a summary carries summaries in place of items");
        assert_eq!((&located["page"]["offset"], &located["page"]["totalCount"]), (&json!(1), &json!(2)));
        assert_eq!(located["summaries"][0]["libraryId"], "photos");
        assert_eq!(located["summaries"][0]["summary"]["name"], "b.png");
        let same = client.list(body(json!({"kind": "offset", "limit": 1, "offset": 1}))).await?;
        assert_eq!((&located["summaries"], &located["page"]["snapshot"]), (&same["summaries"], &same["page"]["snapshot"]));
        Ok(())
    }

    #[tokio::test]
    async fn a_summary_of_an_excluded_location_is_empty() -> TestResult {
        let client = Client::new().await?;
        for path in ["/photos", "/missing"] {
            let body = json!({
                "scope": {"locations": [place("photos", path)], "excludePatterns": [format!("**{path}/**")]},
                "options": {"fields": "summary"},
                "page": {"kind": "offset", "offset": 5},
            });
            let excluded = client.list(body).await?;
            assert_eq!((&excluded["page"]["totalCount"], &excluded["page"]["offset"]), (&json!(0), &json!(5)), "{path}");
            assert_eq!(excluded["summaries"], json!([]), "{path}");
            assert_eq!(excluded["warnings"]["missingLocations"], json!([]), "{path}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_summary_refuses_what_it_cannot_answer() -> TestResult {
        let client = Client::new().await?;
        let (photos, notes) = (place("photos", "/photos"), place("photos", "/photos/notes.txt"));
        let excluded = json!({"locations": [photos], "excludePatterns": ["**/photos/**"]});
        let plain = json!({"locations": [photos]});

        for (scope, fields, page, status) in [
            (&plain, "bogus", json!({"kind": "offset"}), StatusCode::BAD_REQUEST),
            (&plain, "summary", json!({"kind": "offset", "offset": 0, "locate": notes}), StatusCode::BAD_REQUEST),
            (&excluded, "summary", json!({"kind": "offset", "offset": 0, "locate": notes}), StatusCode::BAD_REQUEST),
            (&excluded, "summary", json!({"kind": "offset", "locate": notes}), StatusCode::NOT_FOUND),
            (
                &plain,
                "summary",
                json!({"kind": "offset", "locate": place("photos", "/photos/none")}),
                StatusCode::NOT_FOUND,
            ),
            (
                &plain,
                "summary",
                json!({"kind": "offset", "locate": place("videos", "/photos/notes.txt")}),
                StatusCode::NOT_FOUND,
            ),
        ] {
            let body = json!({"scope": scope, "options": {"fields": fields}, "page": page});
            let response = client.post(ENTRIES, &body).await?;
            assert_eq!(response.status, status, "{body}: {}", response.body);
        }
        Ok(())
    }

    #[tokio::test]
    async fn an_image_and_a_video_carry_their_content_type() -> TestResult {
        let client = Client::new().await?;
        for name in ["Pic.PNG", "clip.mp4"] {
            write(client.root(), &["library", "photos", name])?;
        }
        let folder = client.list(json!({"scope": {"locations": [place("photos", "/photos")]}})).await?;
        let content_type = |name: &str| {
            folder["items"]
                .as_array()
                .and_then(|items| items.iter().find(|item| item["entry"]["name"] == name))
                .and_then(|item| item["entry"]["metadata"]["contentType"].as_str().map(str::to_string))
        };
        assert_eq!(content_type("Pic.PNG").as_deref(), Some("image/png"));
        assert_eq!(content_type("clip.mp4").as_deref(), Some("video/mp4"));
        assert_eq!(content_type("notes.txt"), None);
        assert_eq!(content_type("a.7z"), None);
        Ok(())
    }

    #[tokio::test]
    async fn metadata_answers_each_place_of_several_libraries_in_order() -> TestResult {
        let client = Client::new().await?;
        for path in [["library", "x", "a.png"], ["videos", "x", "b.mp4"]] {
            write(client.root(), &path)?;
        }
        let places = json!({"places": [
            place("videos", "/x/b.mp4"),
            place("photos", "/x/a.png"),
            place("photos", "/x/missing.png"),
            place("nolibrary", "/x"),
            place("photos", "/photos/a.7z/dir"),
        ]});
        let response = client.post(&format!("{ENTRIES}/metadata"), &places).await?;
        assert_eq!(response.status, StatusCode::OK, "{}", response.body);
        let summary = response.body["items"]
            .as_array()
            .ok_or("items is missing")?
            .iter()
            .map(|item| {
                format!(
                    "{}:{}:{}",
                    item["libraryId"].as_str().unwrap_or_default(),
                    item["path"].as_str().unwrap_or_default(),
                    item["error"].as_str().unwrap_or(if item["detail"].is_object() { "ok" } else { "-" })
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            summary,
            [
                "videos:/x/b.mp4:ok",
                "photos:/x/a.png:ok",
                "photos:/x/missing.png:NotFound",
                "nolibrary:/x:NotFound",
                "photos:/photos/a.7z/dir:ok",
            ],
            "one result per place in the order given, and a missing Library fails only its places"
        );
        let duplicated = json!({"places": [place("photos", "/x/a.png"), place("photos", "/x/./a.png")]});
        assert_eq!(client.post(&format!("{ENTRIES}/metadata"), &duplicated).await?.status, StatusCode::BAD_REQUEST);
        Ok(())
    }
}
