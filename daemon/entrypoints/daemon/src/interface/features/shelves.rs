use async_trait::async_trait;
use axum_extra::extract::CookieJar;
use headers::Host;
use http::Method;

use omnius_pxna_engine::model::{DisplayLayout, DisplayValueSet, DisplayValues, FolderSetting, Shelf, ShelfFilter, ShelfInput, ShelfLocation, ShelfScope, ShelfType};
use omnius_pxna_engine::service::{
    library::{LibraryConfig, LibraryRelativePath},
    listing::{FilterRequest, ListOptions, MAX_LOCATIONS, MonthsRequest, Scope, ScopeRequest},
};
use omnius_pxna_interface::{apis, models};

use crate::{
    interface::error::{ApiError, ApiStatus},
    interface::{ApiServer, convert::FromWire, features::preferences::PreferencesModel, session::Claims},
    prelude::*,
};

#[allow(unused_variables)]
#[async_trait]
impl apis::shelves::Shelves for ApiServer {
    type Claims = Claims;

    async fn list_shelves(&self, method: &Method, host: &Host, cookies: &CookieJar, claims: &Self::Claims) -> std::result::Result<apis::shelves::ListShelvesResponse, ()> {
        let locations = self.default_shelf_locations().await;
        let listed = async {
            self.state.shelves.create_default(&claims.user.id, &locations).await?;
            let shelves = self.state.shelves.list(&claims.user.id).await?;
            let default_id = self.state.shelves.default_shelf_id(&claims.user.id).await?;
            Ok::<_, Error>(ShelfModel::list_to_model(shelves, default_id))
        }
        .await;
        Ok(match listed {
            Ok(list) => apis::shelves::ListShelvesResponse::Status200_TheShelves(list),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn create_shelf(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        body: &models::ShelfInput,
    ) -> std::result::Result<apis::shelves::CreateShelfResponse, ()> {
        let created = async {
            let input = ShelfModel::input_from_model(body, &self.state.conf.libraries)?;
            self.state.shelves.create(&claims.user.id, &input).await
        }
        .await;
        Ok(match created {
            Ok(shelf) => apis::shelves::CreateShelfResponse::Status201_TheCreatedShelf(ShelfModel::to_model(shelf)),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn replace_shelf(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::ReplaceShelfPathParams,
        body: &models::ShelfInput,
    ) -> std::result::Result<apis::shelves::ReplaceShelfResponse, ()> {
        let replaced = async {
            let input = ShelfModel::input_from_model(body, &self.state.conf.libraries)?;
            self.state.shelves.replace(&claims.user.id, &path_params.shelf_id, &input).await
        }
        .await;
        Ok(match replaced {
            Ok(shelf) => apis::shelves::ReplaceShelfResponse::Status200_TheSavedShelf(ShelfModel::to_model(shelf)),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn delete_shelf(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::DeleteShelfPathParams,
    ) -> std::result::Result<apis::shelves::DeleteShelfResponse, ()> {
        let deleted = self.state.shelves.delete(&claims.user.id, &path_params.shelf_id).await;
        Ok(match deleted {
            Ok(()) => apis::shelves::DeleteShelfResponse::Status204_TheShelfWasDeleted,
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn reorder_shelves(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        body: &models::ShelfOrder,
    ) -> std::result::Result<apis::shelves::ReorderShelvesResponse, ()> {
        let reordered = async {
            let shelves = self.state.shelves.reorder(&claims.user.id, &body.ids).await?;
            let default_id = self.state.shelves.default_shelf_id(&claims.user.id).await?;
            Ok::<_, Error>(ShelfModel::list_to_model(shelves, default_id))
        }
        .await;
        Ok(match reordered {
            Ok(list) => apis::shelves::ReorderShelvesResponse::Status200_TheShelvesInTheNewOrder(list),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn list_folder_settings(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
    ) -> std::result::Result<apis::shelves::ListFolderSettingsResponse, ()> {
        Ok(match self.state.shelves.folder_settings(&claims.user.id).await {
            Ok(settings) => {
                let settings = settings.into_iter().map(ShelfModel::folder_setting_to_model).collect();
                apis::shelves::ListFolderSettingsResponse::Status200_TheFolderSettings(models::FolderSettingList::new(settings))
            }
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn put_folder_setting(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::PutFolderSettingPathParams,
        query_params: &models::PutFolderSettingQueryParams,
        body: &models::FolderSettingRequest,
    ) -> std::result::Result<apis::shelves::PutFolderSettingResponse, ()> {
        let saved = async {
            let setting = FolderSetting {
                library_id: path_params.library_id.clone(),
                path: ShelfModel::normal_path(&path_params.library_id, &query_params.path)?,
                display: ShelfModel::display_from_model(&body.display),
            };
            self.state.shelves.put_folder_setting(&claims.user.id, &setting).await?;
            Ok::<_, Error>(setting)
        }
        .await;
        Ok(match saved {
            Ok(setting) => apis::shelves::PutFolderSettingResponse::Status200_TheSavedSettings(ShelfModel::folder_setting_to_model(setting)),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn delete_folder_setting(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::DeleteFolderSettingPathParams,
        query_params: &models::DeleteFolderSettingQueryParams,
    ) -> std::result::Result<apis::shelves::DeleteFolderSettingResponse, ()> {
        let deleted = async {
            let path = ShelfModel::normal_path(&path_params.library_id, &query_params.path)?;
            self.state.shelves.delete_folder_setting(&claims.user.id, &path_params.library_id, &path).await?;
            Ok::<_, Error>(())
        }
        .await;
        Ok(match deleted {
            Ok(()) => apis::shelves::DeleteFolderSettingResponse::Status204_TheSettingsWereRemoved,
            Err(error) => ApiError::from(error).into(),
        })
    }
}

impl ApiServer {
    /// Where the default Shelf locations come from: the roots of the configured Libraries that `timelineLibraries` of the display preferences names, or of every one
    /// when none is saved or none of the saved ones is configured, in the order of the configuration. Preferences that cannot be read count as none saved.
    async fn default_shelf_locations(&self) -> Vec<ShelfLocation> {
        let named = match self.state.preferences.get().await {
            Ok(preferences) => preferences.timeline_libraries.unwrap_or_default(),
            Err(error) => {
                warn!(?error, "shelves: cannot read the display preferences");
                Vec::new()
            }
        };
        let libraries = &self.state.conf.libraries;
        let any_named = libraries.iter().any(|library| named.contains(&library.id));
        libraries
            .iter()
            .filter(|library| !any_named || named.contains(&library.id))
            .take(MAX_LOCATIONS)
            .map(|library| ShelfLocation {
                library_id: library.id.clone(),
                path: "/".to_string(),
            })
            .collect()
    }
}

impl From<ApiError> for apis::shelves::ListShelvesResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::shelves::CreateShelfResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::shelves::ReplaceShelfResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::shelves::DeleteShelfResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::shelves::ReorderShelvesResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::shelves::ListFolderSettingsResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::shelves::PutFolderSettingResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::shelves::DeleteFolderSettingResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

/// Maps the Shelves and folder settings of the engine to and from the API's types, and checks what the engine cannot.
struct ShelfModel;

impl ShelfModel {
    /// The Shelf a request saves. Its locations and patterns are checked as a listing body is, and each location's path is turned into normal form.
    /// Whether a location names anything is not checked. An omitted pattern list gets the defaults of a new Shelf.
    fn input_from_model(model: &models::ShelfInput, libraries: &[LibraryConfig]) -> Result<ShelfInput> {
        let shelf_type = Self::type_from_model(model.r_type);
        let patterns = model
            .scope
            .exclude_patterns
            .clone()
            .unwrap_or_else(|| ShelfScope::DEFAULT_EXCLUDE_PATTERNS.iter().map(|pattern| pattern.to_string()).collect());
        let mut entry_scope = ScopeRequest::new(FromWire::places(&model.scope.locations));
        entry_scope.exclude_patterns = Some(patterns.clone());
        let (recursive, inside_archives) = match shelf_type {
            ShelfType::Normal => (false, false),
            ShelfType::Timeline => (true, true),
        };
        entry_scope.recursive = Some(recursive);
        entry_scope.inside_archives = Some(inside_archives);
        let mut request = MonthsRequest::new(entry_scope.clone());
        request.filter = model.filter.as_ref().map(Self::entry_filter_from_shelf_filter);
        ListOptions::from_entry_months(&request)?;
        Scope::from_request(&entry_scope, libraries)?;

        let normal = |places: &[models::LibraryPath]| {
            places
                .iter()
                .map(|place| {
                    Ok(ShelfLocation {
                        library_id: place.library_id.clone(),
                        path: LibraryRelativePath::parse(&place.path)?.absolute(),
                    })
                })
                .collect::<Result<Vec<_>>>()
        };
        let locations = normal(&model.scope.locations)?;
        Ok(ShelfInput {
            name: model.name.clone(),
            shelf_type,
            scope: ShelfScope {
                locations,
                exclude_patterns: patterns,
            },
            filter: model.filter.as_ref().map(Self::shelf_filter_from_model).unwrap_or_default(),
            display: model.display.as_ref().map(Self::display_from_model).unwrap_or_default(),
        })
    }

    /// The normal form of the path of a folder of the folder settings.
    fn normal_path(library_id: &str, path: &str) -> Result<String> {
        if !LibraryConfig::is_valid_id(library_id) {
            return Err(Error::new(ErrorKind::InvalidInput).with_public_message(format!("not a valid library id: {library_id:?}")));
        }
        Ok(LibraryRelativePath::parse(path)?.absolute())
    }

    fn list_to_model(shelves: Vec<Shelf>, default_shelf_id: Option<String>) -> models::ShelfList {
        let mut list = models::ShelfList::new(shelves.into_iter().map(Self::to_model).collect());
        list.default_shelf_id = default_shelf_id;
        list
    }

    fn to_model(shelf: Shelf) -> models::Shelf {
        let places = |places: Vec<ShelfLocation>| places.into_iter().map(|place| models::LibraryPath::new(place.library_id, place.path)).collect::<Vec<_>>();
        let mut scope = models::ShelfScope::new(places(shelf.scope.locations));
        scope.exclude_patterns = Some(shelf.scope.exclude_patterns);

        let mut filter = models::ShelfFilter::new();
        filter.rating = shelf.filter.rating;
        filter.tags = shelf.filter.tags.map(|tags| tags.into_iter().map(models::TagName).collect());
        filter.kinds = shelf.filter.kinds;

        let shelf_type = match shelf.shelf_type {
            ShelfType::Normal => models::ShelfType::Normal,
            ShelfType::Timeline => models::ShelfType::Timeline,
        };
        models::Shelf::new(shelf.id, shelf.name, shelf_type, scope, filter, Self::display_to_model(shelf.display))
    }

    fn type_from_model(model: models::ShelfType) -> ShelfType {
        match model {
            models::ShelfType::Normal => ShelfType::Normal,
            models::ShelfType::Timeline => ShelfType::Timeline,
        }
    }

    fn shelf_filter_from_model(model: &models::ShelfFilter) -> ShelfFilter {
        ShelfFilter {
            rating: model.rating.clone(),
            tags: model.tags.as_ref().map(|tags| tags.iter().map(|tag| tag.0.clone()).collect()),
            kinds: model.kinds.clone(),
        }
    }

    fn entry_filter_from_shelf_filter(model: &models::ShelfFilter) -> FilterRequest {
        FilterRequest {
            query: None,
            rating: model.rating.clone(),
            tags: model.tags.as_ref().map(|tags| tags.iter().map(|tag| tag.0.clone()).collect()),
            kinds: model.kinds.clone(),
        }
    }

    fn folder_setting_to_model(setting: FolderSetting) -> models::FolderSetting {
        models::FolderSetting::new(setting.library_id, setting.path, Self::display_to_model(setting.display))
    }

    fn display_to_model(display: DisplayValues) -> models::DisplayValues {
        let mut model = models::DisplayValues::new();
        model.wide = display.wide.map(Self::set_to_model);
        model.narrow = display.narrow.map(Self::set_to_model);
        model.sort = display.sort.map(PreferencesModel::sort_to_model);
        model.archive_open = display.archive_open.map(PreferencesModel::archive_open_to_model);
        model
    }

    fn display_from_model(model: &models::DisplayValues) -> DisplayValues {
        DisplayValues {
            wide: model.wide.as_ref().map(Self::set_from_model),
            narrow: model.narrow.as_ref().map(Self::set_from_model),
            sort: model.sort.as_ref().map(PreferencesModel::sort_from_model),
            archive_open: model.archive_open.map(PreferencesModel::archive_open_from_model),
        }
    }

    fn set_to_model(set: DisplayValueSet) -> models::DisplayValueSet {
        let mut model = models::DisplayValueSet::new();
        model.view = set.view.map(|view| match view {
            DisplayLayout::Grid => models::DisplayLayout::Grid,
            DisplayLayout::List => models::DisplayLayout::List,
            DisplayLayout::Timeline => models::DisplayLayout::Timeline,
        });
        model.tile_size = set.tile_size.map(u32::from);
        model.thumbnail_shape = set.thumbnail_shape.map(PreferencesModel::thumbnail_shape_to_model);
        model
    }

    fn set_from_model(model: &models::DisplayValueSet) -> DisplayValueSet {
        DisplayValueSet {
            view: model.view.map(|view| match view {
                models::DisplayLayout::Grid => DisplayLayout::Grid,
                models::DisplayLayout::List => DisplayLayout::List,
                models::DisplayLayout::Timeline => DisplayLayout::Timeline,
            }),
            // A value that does not fit in u8 is out of range, which the engine rejects.
            tile_size: model.tile_size.map(|size| u8::try_from(size).unwrap_or(u8::MAX)),
            thumbnail_shape: model.thumbnail_shape.map(PreferencesModel::thumbnail_shape_from_model),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, sync::Arc};

    use http::StatusCode;
    use serde_json::{Value, json};
    use testresult::TestResult;

    use omnius_pxna_engine::service::database::DatabaseBootstrap;
    use omnius_pxna_engine::service::listing::MAX_EXCLUDE_PATTERNS;
    use omnius_pxna_engine::service::storage::ArchiveOptions;

    use crate::{config::DaemonConfig, interface::test_support::*, state::DaemonState};

    use super::*;

    /// A router over its own state, with an owner signed in by a Bearer token.
    struct Client {
        fixture: Fixture,
        router: axum::Router,
        bearer: String,
    }

    impl Client {
        async fn new() -> TestResult<Self> {
            let fixture = fixture(ArchiveOptions::default()).await?;
            let router = router(&fixture);
            let setup = send(&router, Method::POST, "/api/v1/setup", &[], credentials("owner", "password1", "bearer")).await?;
            let bearer = bearer(&setup)?;
            Ok(Self { fixture, router, bearer })
        }

        /// Another daemon over the same state, with the configuration changed.
        async fn restart(&mut self, change: impl FnOnce(&mut DaemonConfig)) -> TestResult {
            let mut conf = self.fixture.server.state.conf.clone();
            change(&mut conf);
            self.fixture.server = ApiServer {
                state: Arc::new(DaemonState::new(conf).await?),
            };
            self.router = router(&self.fixture);
            Ok(())
        }

        async fn send(&self, method: Method, path: &str, body: Option<Value>) -> TestResult<HttpResponse> {
            let headers = &[("authorization", self.bearer.as_str())];
            send(&self.router, method, &format!("/api/v1{path}"), headers, body).await
        }

        async fn shelves(&self) -> TestResult<Vec<Value>> {
            let response = self.send(Method::GET, "/shelves", None).await?;
            assert_eq!(response.status, StatusCode::OK, "{}", response.body);
            Ok(response.body["shelves"].as_array().ok_or("shelves is missing")?.clone())
        }

        async fn create(&self, body: Value) -> TestResult<Value> {
            let response = self.send(Method::POST, "/shelves", Some(body)).await?;
            assert_eq!(response.status, StatusCode::CREATED, "{}", response.body);
            Ok(response.body)
        }

        async fn folder_settings(&self) -> TestResult<Value> {
            let response = self.send(Method::GET, "/folder-settings", None).await?;
            assert_eq!(response.status, StatusCode::OK, "{}", response.body);
            Ok(response.body["settings"].clone())
        }
    }

    fn shelf(name: &str) -> Value {
        json!({"name": name, "type": "normal", "scope": {"locations": [{"libraryId": "photos", "path": "/photos"}], "excludePatterns": []}})
    }

    /// The path of the folder settings of `path`, relative to `/api/v1`.
    fn setting_uri(library_id: &str, path: &str) -> String {
        format!("/libraries/{library_id}/entries/folder-settings?path={path}")
    }

    fn place(library_id: &str, path: &str) -> Value {
        json!({"libraryId": library_id, "path": path})
    }

    fn names(shelves: &[Value]) -> Vec<&str> {
        shelves.iter().filter_map(|shelf| shelf["name"].as_str()).collect()
    }

    fn location_libraries(shelf: &Value) -> Vec<&str> {
        shelf["scope"]["locations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|location| location["libraryId"].as_str())
            .collect()
    }

    #[tokio::test]
    async fn a_shelf_created_or_replaced_without_patterns_gets_the_defaults() -> TestResult {
        let client = Client::new().await?;
        let defaults = json!(["**/@eaDir/**", "**/._*", "**/#recycle/**", "**/#snapshot/**", "**/.stversions/**", "**/.stfolder/**"]);
        let body = json!({"name": "New", "type": "normal", "scope": {"locations": [place("photos", "/")]}});
        let created = client.create(body.clone()).await?;
        assert_eq!(created["scope"]["excludePatterns"], defaults);

        let replaced = client.send(Method::PUT, &format!("/shelves/{}", created["id"].as_str().ok_or("id")?), Some(body)).await?;
        assert_eq!(replaced.status, StatusCode::OK, "{}", replaced.body);
        assert_eq!(replaced.body["scope"]["excludePatterns"], defaults);

        let explicit = client
            .create(json!({"name": "Empty", "type": "normal", "scope": {"locations": [place("photos", "/")], "excludePatterns": []}}))
            .await?;
        assert_eq!(explicit["scope"]["excludePatterns"], json!([]));
        Ok(())
    }

    #[tokio::test]
    async fn the_default_shelf_locations_follow_the_preferences_and_the_configuration() -> TestResult {
        for (saved, expected) in [
            (vec!["videos"], vec!["videos"]),
            (vec!["videos", "gone", "photos"], vec!["photos", "videos"]),
            (vec!["gone"], vec!["photos", "videos"]),
        ] {
            let client = Client::new().await?;
            let mut preferences = client.send(Method::GET, "/preferences", None).await?.body;
            preferences["timelineLibraries"] = json!(saved);
            assert_eq!(client.send(Method::PUT, "/preferences", Some(preferences)).await?.status, StatusCode::OK);
            let roots = expected.iter().map(|id| place(id, "/")).collect::<Vec<_>>();
            assert_eq!(client.shelves().await?[0]["scope"]["locations"], json!(roots), "{saved:?}");
        }
        Ok(())
    }

    // Preferences saved by another version can fail to read, which must not take the Shelves down with them.
    #[tokio::test]
    async fn preferences_that_cannot_be_read_count_as_none_saved() -> TestResult {
        let client = Client::new().await?;
        let db = DatabaseBootstrap::connect(&client.fixture.server.state.conf.core.state_dir).await?;
        sqlx::query("INSERT INTO preferences (id, value) VALUES (1, 'broken')").execute(&db).await?;
        assert_eq!(client.send(Method::GET, "/preferences", None).await?.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(location_libraries(&client.shelves().await?[0]), ["photos", "videos"]);
        Ok(())
    }

    #[tokio::test]
    async fn the_default_shelf_waits_for_a_library_and_starts_at_the_first_of_them() -> TestResult {
        let mut client = Client::new().await?;
        client.restart(|conf| conf.libraries.clear()).await?;
        assert!(client.shelves().await?.is_empty());

        let root = PathBuf::from(&client.fixture._dir.path()).join("library");
        let ids = (0..MAX_LOCATIONS + 6).map(|index| format!("lib{index:02}")).collect::<Vec<_>>();
        let libraries = ids
            .iter()
            .map(|id| LibraryConfig {
                id: id.clone(),
                name: id.clone(),
                path: root.clone(),
                readonly: true,
            })
            .collect::<Vec<_>>();
        client.restart(|conf| conf.libraries = libraries).await?;
        let shelves = client.shelves().await?;
        assert_eq!(names(&shelves), ["Timeline"]);
        assert_eq!(location_libraries(&shelves[0]), ids[..MAX_LOCATIONS].iter().map(String::as_str).collect::<Vec<_>>());
        Ok(())
    }

    #[tokio::test]
    async fn a_shelf_is_saved_and_answered_in_normal_form() -> TestResult {
        let client = Client::new().await?;
        let full = json!({
            "name": "  Trips  ",
            "type": "timeline",
            "scope": {
                "locations": [place("photos", "/photos/../a/./b/"), place("photos", "/a/b"), place("gone", "/missing")],
                "excludePatterns": ["**/cache/**", "x", "**/cache/**"],
            },
            "filter": {"rating": "none", "tags": [" trip "], "kinds": ["folder", "other"]},
            "display": {
                "wide": {"view": "grid", "tileSize": 5, "thumbnailShape": "fit"},
                "narrow": {"view": "list"},
                "sort": {"key": "modified_at", "order": "desc"},
                "archiveOpen": "viewer",
            },
        });
        let created = client.create(full.clone()).await?;
        assert_eq!((created["name"].as_str(), created["type"].as_str()), (Some("Trips"), Some("timeline")));
        assert_eq!(
            created["scope"],
            json!({
                "locations": [place("photos", "/a/b"), place("photos", "/a/b"), place("gone", "/missing")],
                "excludePatterns": ["**/cache/**", "x", "**/cache/**"],
            }),
            "a location that names nothing and a pattern given twice are saved, in normal form"
        );
        assert_eq!(created["filter"], full["filter"]);
        assert_eq!(created["display"], full["display"]);
        assert_eq!(client.shelves().await?[0], created);
        let plain = client.create(shelf("Plain")).await?;
        assert_eq!((&plain["filter"], &plain["display"]), (&json!({}), &json!({})));
        Ok(())
    }

    #[tokio::test]
    async fn shelf_requests_answer_their_statuses_and_name_the_default_shelf() -> TestResult {
        let client = Client::new().await?;
        let listed = client.send(Method::GET, "/shelves", None).await?;
        let default = listed.body["shelves"][0]["id"].clone();
        assert_eq!(listed.body["defaultShelfId"], default);
        let id = client.create(shelf("New")).await?["id"].clone();
        let path = format!("/shelves/{}", id.as_str().ok_or("id")?);

        let replaced = client.send(Method::PUT, &path, Some(shelf("Replaced"))).await?;
        assert_eq!((replaced.status, &replaced.body["id"]), (StatusCode::OK, &id), "{}", replaced.body);
        let reordered = client.send(Method::PUT, "/shelves/order", Some(json!({"ids": [id, default]}))).await?;
        assert_eq!(reordered.status, StatusCode::OK, "{}", reordered.body);
        assert_eq!(names(reordered.body["shelves"].as_array().ok_or("shelves")?), ["Replaced", "Timeline"]);
        assert_eq!(reordered.body["defaultShelfId"], default);
        let refused = client.send(Method::PUT, "/shelves/order", Some(json!({"ids": [id]}))).await?;
        assert_eq!((refused.status, refused.body["code"].as_str()), (StatusCode::BAD_REQUEST, Some("InvalidRequest")));

        assert_eq!(client.send(Method::DELETE, &path, None).await?.status, StatusCode::NO_CONTENT);
        for response in [client.send(Method::DELETE, &path, None).await?, client.send(Method::PUT, &path, Some(shelf("x"))).await?] {
            assert_eq!((response.status, response.body["code"].as_str()), (StatusCode::NOT_FOUND, Some("NotFound")));
        }

        let path = format!("/shelves/{}", default.as_str().ok_or("id")?);
        assert_eq!(client.send(Method::DELETE, &path, None).await?.status, StatusCode::NO_CONTENT);
        let after = client.send(Method::GET, "/shelves", None).await?;
        assert!(after.body.get("defaultShelfId").is_none(), "{}", after.body);
        Ok(())
    }

    #[tokio::test]
    async fn another_users_shelves_are_not_served() -> TestResult {
        let client = Client::new().await?;
        let location = ShelfLocation {
            library_id: "photos".to_string(),
            path: "/".to_string(),
        };
        let theirs = client.fixture.server.state.shelves.create("usr_other", &ShelfInput::default_shelf(&[location])).await?;
        let mine = client.shelves().await?;
        assert_eq!(mine.len(), 1);
        assert_ne!(mine[0]["id"], json!(theirs.id));
        let path = format!("/shelves/{}", theirs.id);
        assert_eq!(client.send(Method::PUT, &path, Some(shelf("x"))).await?.status, StatusCode::NOT_FOUND);
        assert_eq!(client.send(Method::DELETE, &path, None).await?.status, StatusCode::NOT_FOUND);
        Ok(())
    }

    #[tokio::test]
    async fn a_shelf_that_list_entry_months_would_refuse_is_not_saved() -> TestResult {
        let client = Client::new().await?;
        let saved = client.create(shelf("saved")).await?;
        let path = format!("/shelves/{}", saved["id"].as_str().ok_or("id")?);
        let location = place("photos", "/");
        let refused = [
            json!({"scope": {"locations": []}}),
            json!({"scope": {"locations": vec![location.clone(); MAX_LOCATIONS + 1]}}),
            json!({"scope": {"locations": [place("..", "/")]}}),
            json!({"scope": {"locations": [place("a/b", "/")]}}),
            json!({"scope": {"locations": [place("photos", "/..")]}}),
            json!({"scope": {"locations": [place("photos", "a\\b")]}}),
            json!({"scope": {"locations": [location]}, "filter": {"rating": "great"}}),
            json!({"scope": {"locations": [location]}, "filter": {"tags": ["   "]}}),
            json!({"scope": {"locations": [location]}, "filter": {"kinds": ["movie"]}}),
            json!({"scope": {"locations": [location], "excludePatterns": vec!["**".to_string(); MAX_EXCLUDE_PATTERNS + 1]}}),
            json!({"scope": {"locations": [location], "excludePatterns": ["["]}}),
        ];
        for body in refused {
            let months = client.send(Method::POST, "/entries/months", Some(body.clone())).await?;
            assert_eq!(months.status, StatusCode::BAD_REQUEST, "{body}");
            let mut body = body;
            body["name"] = json!("refused");
            body["type"] = json!("normal");
            for response in [
                client.send(Method::POST, "/shelves", Some(body.clone())).await?,
                client.send(Method::PUT, &path, Some(body.clone())).await?,
            ] {
                assert_eq!(response.status, StatusCode::BAD_REQUEST, "{body}");
            }
        }

        assert_eq!(names(&client.shelves().await?), ["saved", "Timeline"], "nothing refused is saved");
        Ok(())
    }

    #[tokio::test]
    async fn folder_settings_are_saved_by_the_normal_form_and_removed() -> TestResult {
        let client = Client::new().await?;
        assert_eq!(client.folder_settings().await?, json!([]));
        let saved = client
            .send(
                Method::PUT,
                &setting_uri("photos", "x/../photos/a.7z/./dir/"),
                Some(json!({"display": {"wide": {"view": "list", "tileSize": 1}}})),
            )
            .await?;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
        assert_eq!(
            saved.body,
            json!({"libraryId": "photos", "path": "/photos/a.7z/dir", "display": {"wide": {"view": "list", "tileSize": 1}}})
        );

        assert_eq!(client.folder_settings().await?, json!([saved.body]));

        for (library_id, path) in [("photos", "/.."), ("..", "/")] {
            let response = client.send(Method::PUT, &setting_uri(library_id, path), Some(json!({"display": {}}))).await?;
            assert_eq!(
                (response.status, response.body["code"].as_str()),
                (StatusCode::BAD_REQUEST, Some("InvalidRequest")),
                "{library_id} {path}"
            );
        }

        let target = setting_uri("photos", "/photos/./a.7z/dir");
        assert_eq!(client.send(Method::DELETE, &target, None).await?.status, StatusCode::NO_CONTENT);
        assert_eq!(client.folder_settings().await?, json!([]));
        let missing = client.send(Method::DELETE, &target, None).await?;
        assert_eq!((missing.status, missing.body["code"].as_str()), (StatusCode::NOT_FOUND, Some("NotFound")));
        let invalid = client.send(Method::DELETE, &setting_uri("photos", "/.."), None).await?;
        assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[tokio::test]
    async fn a_listing_leaves_out_the_excluded_places_of_a_shelf_scope() -> TestResult {
        let client = Client::new().await?;
        let photos = client.fixture.server.state.conf.libraries[0].path.clone();
        let (a, b) = (photos.join("a"), photos.join("b"));
        for path in [a.join("one.png"), a.join("cache").join("two.png"), b.join("three.png")] {
            std::fs::create_dir_all(path.parent().ok_or("parent")?)?;
            std::fs::write(path, b"image")?;
        }
        let scope = json!({"locations": [place("photos", "/a"), place("photos", "/b")], "excludePatterns": ["**/a/cache/**"], "recursive": true});
        let listed = client.send(Method::POST, "/entries", Some(json!({"scope": scope}))).await?;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
        let found = listed.body["items"]
            .as_array()
            .ok_or("items")?
            .iter()
            .filter_map(|item| item["entry"]["path"].as_str())
            .collect::<Vec<_>>();
        assert_eq!(found, ["/a/one.png", "/b/three.png"]);
        assert_eq!(listed.body["page"]["totalCount"], 2);

        let months = client.send(Method::POST, "/entries/months", Some(json!({"scope": scope}))).await?;
        assert_eq!(months.status, StatusCode::OK, "{}", months.body);
        let total: u64 = months.body["months"].as_array().ok_or("months")?.iter().filter_map(|month| month["count"].as_u64()).sum();
        assert!(total <= 2, "the months count none of the excluded place: {}", months.body);

        let bad = json!({"locations": [place("photos", "/")], "excludePatterns": ["["]});
        for path in ["/entries", "/entries/months"] {
            let response = client.send(Method::POST, path, Some(json!({"scope": bad}))).await?;
            assert_eq!(response.status, StatusCode::BAD_REQUEST, "{path}");
        }
        Ok(())
    }
}
