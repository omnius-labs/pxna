//! What a caller asks of a listing, as plain values that no transport defines.
//! A transport builds these from its own request, so the listing never sees its representation.

/// A location named by its Library id and the path as it was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
// omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "camelCase"))]
pub struct Place {
    pub library_id: String,
    pub path: String,
}

impl Place {
    pub fn new(library_id: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            library_id: library_id.into(),
            path: path.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
// omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "camelCase"))]
pub struct ScopeRequest {
    pub locations: Vec<Place>,
    pub exclude_patterns: Option<Vec<String>>,
    pub recursive: Option<bool>,
    pub inside_archives: Option<bool>,
}

impl ScopeRequest {
    pub fn new(locations: Vec<Place>) -> Self {
        Self {
            locations,
            exclude_patterns: None,
            recursive: None,
            inside_archives: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
// omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "camelCase"))]
pub struct FilterRequest {
    pub query: Option<String>,
    pub rating: Option<String>,
    pub tags: Option<Vec<String>>,
    pub kinds: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "lowercase"))]
pub enum PageKind {
    Offset,
    Cursor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
// omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "camelCase"))]
pub struct PageRequest {
    pub kind: PageKind,
    pub limit: Option<u32>,
    pub offset: Option<u64>,
    pub locate: Option<Place>,
    pub after: Option<String>,
    pub before: Option<String>,
    pub month: Option<String>,
    pub around: Option<Place>,
}

impl PageRequest {
    pub fn new(kind: PageKind) -> Self {
        Self {
            kind,
            limit: None,
            offset: None,
            locate: None,
            after: None,
            before: None,
            month: None,
            around: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
// omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "camelCase"))]
pub struct ListRequestOptions {
    pub folders_first: Option<bool>,
    pub include_hidden: Option<bool>,
    /// `full` or `summary`.
    pub fields: Option<String>,
}

/// The request of a listing of a Scope: the Scope and its Filter, the options, the order and the page.
#[derive(Debug, Clone, PartialEq, Eq)]
// omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "camelCase"))]
pub struct ListRequest {
    pub scope: ScopeRequest,
    pub filter: Option<FilterRequest>,
    pub options: Option<ListRequestOptions>,
    pub sort: Option<String>,
    pub order: Option<String>,
    pub page: Option<PageRequest>,
}

impl ListRequest {
    // omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
    #[cfg(test)]
    pub fn new(scope: ScopeRequest) -> Self {
        Self {
            scope,
            filter: None,
            options: None,
            sort: None,
            order: None,
            page: None,
        }
    }
}

/// The request for the per-month counts of a Scope.
#[derive(Debug, Clone, PartialEq, Eq)]
// omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "camelCase"))]
pub struct MonthsRequest {
    pub scope: ScopeRequest,
    pub filter: Option<FilterRequest>,
}

impl MonthsRequest {
    pub fn new(scope: ScopeRequest) -> Self {
        Self { scope, filter: None }
    }
}
