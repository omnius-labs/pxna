use async_trait::async_trait;
use axum_extra::extract::CookieJar;
use headers::Host;
use http::Method;

use omnius_pxna_engine::model::{DisplayLayout, DisplayValueSet, DisplayValues, FolderSetting, Shelf, ShelfFilter, ShelfInput, ShelfLocation, ShelfScope, ShelfType};
use omnius_pxna_interface::{apis, models};

use crate::{
    config::LibraryConfig,
    error::{ApiError, ApiStatus},
    interface::{ApiServer, features::preferences::PreferencesModel, session::Claims},
    prelude::*,
    service::{
        library::LibraryRelativePath,
        listing::{ListOptions, MAX_LOCATIONS, Scope},
        mutation::SHELF_OBSERVER,
    },
};

#[allow(unused_variables)]
#[async_trait]
impl apis::shelves::Shelves for ApiServer {
    type Claims = Claims;

    async fn list_shelves(&self, method: &Method, host: &Host, cookies: &CookieJar, claims: &Self::Claims) -> std::result::Result<apis::shelves::ListShelvesResponse, ()> {
        let locations = self.default_shelf_locations().await;
        let listed = async {
            if !locations.is_empty() && self.state.shelves.needs_default_shelf(&claims.user.id).await? {
                let shelves = self.state.shelves.clone();
                let user_id = claims.user.id.clone();
                self.state
                    .changes
                    .command(SHELF_OBSERVER, async move { Ok::<_, Error>(shelves.create_default(&user_id, &locations).await?) })
                    .await?;
            }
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
            let shelves = self.state.shelves.clone();
            let user_id = claims.user.id.clone();
            let shelf = self
                .state
                .changes
                .command(SHELF_OBSERVER, async move { Ok::<_, Error>(shelves.create(&user_id, &input).await?) })
                .await?;
            Ok::<_, Error>(shelf)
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
            let shelves = self.state.shelves.clone();
            let user_id = claims.user.id.clone();
            let shelf_id = path_params.shelf_id.clone();
            let shelf = self
                .state
                .changes
                .command(SHELF_OBSERVER, async move { Ok::<_, Error>(shelves.replace(&user_id, &shelf_id, &input).await?) })
                .await?;
            Ok::<_, Error>(shelf)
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
        let shelves = self.state.shelves.clone();
        let user_id = claims.user.id.clone();
        let shelf_id = path_params.shelf_id.clone();
        let deleted = self
            .state
            .changes
            .command(SHELF_OBSERVER, async move {
                shelves.delete(&user_id, &shelf_id).await?;
                Ok(())
            })
            .await;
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
            let service = self.state.shelves.clone();
            let user_id = claims.user.id.clone();
            let ids = body.ids.clone();
            let shelves = self
                .state
                .changes
                .command(SHELF_OBSERVER, async move { Ok::<_, Error>(service.reorder(&user_id, &ids).await?) })
                .await?;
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
            Err(error) => ApiError::from(Error::from(error)).into(),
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
            let shelves = self.state.shelves.clone();
            let user_id = claims.user.id.clone();
            let setting = self
                .state
                .changes
                .command(SHELF_OBSERVER, async move {
                    shelves.put_folder_setting(&user_id, &setting).await?;
                    Ok::<_, Error>(setting)
                })
                .await?;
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
            let shelves = self.state.shelves.clone();
            let user_id = claims.user.id.clone();
            let library_id = path_params.library_id.clone();
            self.state
                .changes
                .command(SHELF_OBSERVER, async move {
                    shelves.delete_folder_setting(&user_id, &library_id, &path).await?;
                    Ok(())
                })
                .await?;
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
        let mut entry_scope = models::EntryScope::new(model.scope.locations.clone());
        entry_scope.exclude_patterns = Some(patterns.clone());
        let (recursive, inside_archives) = match shelf_type {
            ShelfType::Normal => (false, false),
            ShelfType::Timeline => (true, true),
        };
        entry_scope.recursive = Some(recursive);
        entry_scope.inside_archives = Some(inside_archives);
        let mut request = models::EntryMonthsRequest::new(entry_scope.clone());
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
            return Err(Error::new(ErrorKind::InvalidInput).with_message(format!("not a valid library id: {library_id:?}")));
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

    fn entry_filter_from_shelf_filter(model: &models::ShelfFilter) -> models::EntryFilter {
        let mut filter = models::EntryFilter::new();
        filter.rating = model.rating.clone();
        filter.tags = model.tags.clone();
        filter.kinds = model.kinds.clone();
        filter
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
    use omnius_pxna_engine::service::ArchiveOptions;
    use serde_json::{Value, json};
    use testresult::TestResult;

    use super::*;
    use crate::service::listing::MAX_EXCLUDE_PATTERNS;
    use crate::{config::DaemonConfig, db::DatabaseBootstrap, interface::server::tests::*, state::DaemonState};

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

    #[tokio::test]
    async fn a_copy_over_an_archive_or_a_file_clears_the_folder_settings_at_its_path_test() -> TestResult {
        let client = Client::new().await?;
        let state = &client.fixture.server.state;
        let root = state.conf.libraries[0].path.clone();
        std::fs::create_dir_all(root.join("photos/dir"))?;
        std::fs::write(root.join("photos/dir/in.txt"), b"in")?;
        std::fs::write(root.join("photos/target.txt"), b"old")?;
        std::fs::write(root.join("photos/keep.txt"), b"keep")?;
        for path in ["/photos/a.7z", "/photos/target.txt", "/photos/keep.txt"] {
            let response = client
                .send(
                    Method::PUT,
                    &setting_uri("photos", path),
                    Some(json!({"display": {"wide": {"view": "list", "tileSize": 1}}})),
                )
                .await?;
            assert_eq!(response.status, StatusCode::OK, "{path}: {}", response.body);
        }
        let paths = |settings: &Value| {
            settings
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|setting| setting["path"].as_str().map(str::to_string))
                .collect::<Vec<_>>()
        };
        assert_eq!(paths(&client.folder_settings().await?).len(), 3);

        // A file copied over an archive, and a folder copied over a file, each replace what stood at their destination.
        for (source, folder, destination) in [("/photos/notes.txt", false, "/photos/a.7z"), ("/photos/dir", true, "/photos/target.txt")] {
            let body = json!({
                "sources": [{"libraryId": "photos", "path": source, "view": if folder { "folder" } else { "file" }}],
                "destination": {"libraryId": "photos", "path": destination},
                "conflict": "overwrite",
            });
            let started = client.send(Method::POST, "/entries/copy", Some(body)).await?;
            assert!(started.status.is_success(), "{}", started.body);
            let id = started.body["operation"]["id"].as_str().ok_or("the operation has no id")?.to_string();
            assert_eq!(wait_operation(state, &id).await?.status, models::OperationStatus::Succeeded);
        }

        assert_eq!(std::fs::read(root.join("photos/a.7z"))?, b"plain", "the archive was replaced by the file");
        assert_eq!(std::fs::read(root.join("photos/target.txt/in.txt"))?, b"in", "the file was replaced by the folder");
        assert_eq!(
            paths(&client.folder_settings().await?),
            ["/photos/keep.txt"],
            "only the settings of paths that nothing replaced are left"
        );
        Ok(())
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

    async fn save_timeline_libraries(client: &Client, ids: &[&str]) -> TestResult {
        let mut preferences = client.send(Method::GET, "/preferences", None).await?.body;
        preferences["timelineLibraries"] = json!(ids);
        let response = client.send(Method::PUT, "/preferences", Some(preferences)).await?;
        assert_eq!(response.status, StatusCode::OK);
        Ok(())
    }

    #[tokio::test]
    async fn the_first_read_creates_the_default_shelf_once_test() -> TestResult {
        let client = Client::new().await?;
        let shelves = client.shelves().await?;
        assert_eq!(names(&shelves), ["Timeline"]);
        let default = &shelves[0];
        assert_eq!(
            default["scope"],
            json!({"locations": [place("photos", "/"), place("videos", "/")], "excludePatterns": ["**/@eaDir/**", "**/._*", "**/#recycle/**", "**/#snapshot/**", "**/.stversions/**", "**/.stfolder/**"]})
        );
        assert_eq!(default["type"], "timeline");
        assert_eq!(default["filter"], json!({"kinds": ["image", "video"]}));
        assert_eq!(default["display"], json!({}), "the timeline Layout is the type's, not a display value");

        let deleted = client.send(Method::DELETE, &format!("/shelves/{}", default["id"].as_str().ok_or("id")?), None).await?;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT);
        assert!(client.shelves().await?.is_empty(), "it is not created again");
        Ok(())
    }

    #[tokio::test]
    async fn a_shelf_created_or_replaced_without_patterns_gets_the_defaults_test() -> TestResult {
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
    async fn the_list_names_the_default_shelf_while_it_exists_test() -> TestResult {
        let client = Client::new().await?;
        let listed = client.send(Method::GET, "/shelves", None).await?;
        let default = listed.body["shelves"][0]["id"].as_str().ok_or("id")?.to_string();
        assert_eq!(listed.body["defaultShelfId"], json!(default));

        let other = client
            .create(json!({"name": "Other", "type": "normal", "scope": {"locations": [place("photos", "/a")]}}))
            .await?;
        let reordered = client.send(Method::PUT, "/shelves/order", Some(json!({"ids": [other["id"], default]}))).await?;
        assert_eq!(reordered.status, StatusCode::OK, "{}", reordered.body);
        assert_eq!(reordered.body["defaultShelfId"], json!(default), "reordering names it too");

        client.send(Method::DELETE, &format!("/shelves/{default}"), None).await?;
        let after = client.send(Method::GET, "/shelves", None).await?;
        assert!(after.body.get("defaultShelfId").is_none(), "{}", after.body);
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn two_first_reads_at_once_create_one_default_shelf_test() -> TestResult {
        let client = Client::new().await?;
        let (first, second) = tokio::join!(client.shelves(), client.shelves());
        let (first, second) = (first?, second?);
        assert_eq!(names(&first), ["Timeline"]);
        assert_eq!(first, second);
        assert_eq!(client.shelves().await?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn the_default_shelf_locations_follow_the_preferences_and_the_configuration_test() -> TestResult {
        for (saved, expected) in [
            (vec!["videos"], vec!["videos"]),
            (vec!["videos", "gone", "photos"], vec!["photos", "videos"]),
            (vec!["gone"], vec!["photos", "videos"]),
        ] {
            let client = Client::new().await?;
            save_timeline_libraries(&client, &saved).await?;
            assert_eq!(location_libraries(&client.shelves().await?[0]), expected, "{saved:?}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn preferences_that_cannot_be_read_count_as_none_saved_test() -> TestResult {
        let client = Client::new().await?;
        let db = DatabaseBootstrap::connect(&client.fixture.server.state.conf.core.state_dir).await?;
        sqlx::query("INSERT INTO preferences (id, value) VALUES (1, 'broken')").execute(&db).await?;
        assert_eq!(client.send(Method::GET, "/preferences", None).await?.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(location_libraries(&client.shelves().await?[0]), ["photos", "videos"]);
        Ok(())
    }

    #[tokio::test]
    async fn the_default_shelf_waits_for_a_library_and_starts_at_the_first_of_them_test() -> TestResult {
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
    async fn shelves_are_created_replaced_reordered_and_deleted_test() -> TestResult {
        let client = Client::new().await?;
        let default = client.shelves().await?[0].clone();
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
        let plain = client.create(shelf("Plain")).await?;
        assert_eq!((&plain["filter"], &plain["display"]), (&json!({}), &json!({})));
        assert_eq!(client.shelves().await?, vec![default.clone(), created.clone(), plain.clone()]);

        let id = created["id"].as_str().ok_or("id")?;
        let replaced = client.send(Method::PUT, &format!("/shelves/{id}"), Some(shelf("Replaced"))).await?;
        assert_eq!(replaced.status, StatusCode::OK, "{}", replaced.body);
        assert_eq!((&replaced.body["id"], &replaced.body["filter"]), (&created["id"], &json!({})));
        assert_eq!(
            (&replaced.body["type"], &replaced.body["scope"]["excludePatterns"]),
            (&json!("normal"), &json!([])),
            "the type and the exclusion patterns are replaced whole"
        );
        assert_eq!(client.shelves().await?[1], replaced.body, "the position is kept");

        let ids = [&plain["id"], &replaced.body["id"], &default["id"]];
        let reordered = client.send(Method::PUT, "/shelves/order", Some(json!({"ids": ids}))).await?;
        assert_eq!(reordered.status, StatusCode::OK, "{}", reordered.body);
        assert_eq!(names(reordered.body["shelves"].as_array().ok_or("shelves")?), ["Plain", "Replaced", "Timeline"]);
        assert_eq!(client.shelves().await?, *reordered.body["shelves"].as_array().ok_or("shelves")?);
        for refused in [json!([ids[0], ids[1]]), json!([ids[0], ids[0], ids[1], ids[2]]), json!([ids[0], ids[1], "shf_unknown"])] {
            let response = client.send(Method::PUT, "/shelves/order", Some(json!({ "ids": refused }))).await?;
            assert_eq!(response.status, StatusCode::BAD_REQUEST, "{refused}");
            assert_eq!(response.body["code"], "InvalidRequest", "{refused}");
        }

        let path = format!("/shelves/{id}");
        assert_eq!(client.send(Method::DELETE, &path, None).await?.status, StatusCode::NO_CONTENT);
        assert_eq!(names(&client.shelves().await?), ["Plain", "Timeline"]);
        for response in [client.send(Method::DELETE, &path, None).await?, client.send(Method::PUT, &path, Some(shelf("x"))).await?] {
            assert_eq!((response.status, response.body["code"].as_str()), (StatusCode::NOT_FOUND, Some("NotFound")));
        }
        Ok(())
    }

    #[tokio::test]
    async fn another_users_shelves_are_not_served_test() -> TestResult {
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
        let order = json!({"ids": [mine[0]["id"], theirs.id]});
        assert_eq!(client.send(Method::PUT, "/shelves/order", Some(order)).await?.status, StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[tokio::test]
    async fn a_shelf_that_list_entry_months_would_refuse_is_not_saved_test() -> TestResult {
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

        for name in ["", "   ", &"x".repeat(101)] {
            let response = client.send(Method::POST, "/shelves", Some(shelf(name))).await?;
            assert_eq!(
                (response.status, response.body["code"].as_str()),
                (StatusCode::BAD_REQUEST, Some("InvalidRequest")),
                "{name:?}"
            );
        }
        let mut tile = shelf("tile");
        tile["display"] = json!({"wide": {"tileSize": 6}});
        assert_eq!(client.send(Method::POST, "/shelves", Some(tile)).await?.status, StatusCode::BAD_REQUEST);
        assert_eq!(names(&client.shelves().await?), ["saved", "Timeline"], "nothing refused is saved");
        Ok(())
    }

    #[tokio::test]
    async fn the_201st_shelf_is_refused_test() -> TestResult {
        let client = Client::new().await?;
        for index in client.shelves().await?.len()..200 {
            client.create(shelf(&format!("shelf {index}"))).await?;
        }
        let response = client.send(Method::POST, "/shelves", Some(shelf("one too many"))).await?;
        assert_eq!((response.status, response.body["code"].as_str()), (StatusCode::BAD_REQUEST, Some("InvalidRequest")));
        assert!(response.body.get("detail").is_none(), "{}", response.body);
        assert_eq!(client.shelves().await?.len(), 200);
        Ok(())
    }

    #[tokio::test]
    async fn folder_settings_are_saved_by_the_normal_form_and_removed_test() -> TestResult {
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

        let replacement = json!({"libraryId": "photos", "path": "/photos/a.7z/dir", "display": {"archiveOpen": "folder"}});
        assert_eq!(
            client
                .send(Method::PUT, &setting_uri("photos", "/photos/a.7z/dir"), Some(json!({"display": {"archiveOpen": "folder"}})))
                .await?
                .status,
            StatusCode::OK
        );
        assert_eq!(client.folder_settings().await?, json!([replacement]));

        for (library_id, path, display) in [
            ("photos", "/photos/a.7z/dir", json!({"wide": {"view": "timeline"}})),
            ("photos", "/photos/a.7z/dir", json!({"narrow": {"view": "timeline"}})),
            ("photos", "/..", json!({})),
            ("..", "/", json!({})),
        ] {
            let response = client.send(Method::PUT, &setting_uri(library_id, path), Some(json!({"display": display}))).await?;
            assert_eq!(
                (response.status, response.body["code"].as_str()),
                (StatusCode::BAD_REQUEST, Some("InvalidRequest")),
                "{library_id} {path} {display}"
            );
        }
        assert_eq!(client.folder_settings().await?, json!([replacement]));

        let target = setting_uri("photos", "/photos/./a.7z/dir");
        assert_eq!(client.send(Method::DELETE, &target, None).await?.status, StatusCode::NO_CONTENT);
        assert_eq!(client.folder_settings().await?, json!([]));
        let missing = client.send(Method::DELETE, &target, None).await?;
        assert_eq!((missing.status, missing.body["code"].as_str()), (StatusCode::NOT_FOUND, Some("NotFound")));
        let invalid = client.send(Method::DELETE, &setting_uri("photos", "/.."), None).await?;
        assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
        Ok(())
    }

    /// The Libraries `photos` and `videos`, both writable, with a Shelf and folder settings that name folders and archives of them.
    struct Tree {
        client: Client,
        photos: PathBuf,
        videos: PathBuf,
    }

    impl Tree {
        /// Makes the files and folders under `photos`, then saves settings of tile size 1, 2, ... for `settings` and a Shelf that locations at `locations`.
        async fn new(files: &[&str], settings: &[(&str, &str)], locations: &[(&str, &str)]) -> TestResult<Self> {
            let mut client = Client::new().await?;
            client.restart(|conf| conf.libraries[1].readonly = false).await?;
            let libraries = &client.fixture.server.state.conf.libraries;
            let (photos, videos) = (libraries[0].path.clone(), libraries[1].path.clone());
            for file in files {
                let path = photos.join(file);
                std::fs::create_dir_all(path.parent().ok_or("parent")?)?;
                std::fs::write(path, file.as_bytes())?;
            }
            let tree = Self { client, photos, videos };
            for (index, (library_id, path)) in settings.iter().enumerate() {
                tree.save_setting(library_id, path, index + 1).await?;
            }
            let locations = locations.iter().map(|(library_id, path)| place(library_id, path)).collect::<Vec<_>>();
            // The default Shelf is left uncreated, so the only Shelf is this one.
            tree.client
                .create(json!({"name": "s", "type": "normal", "scope": {"locations": locations, "excludePatterns": []}}))
                .await?;
            Ok(tree)
        }

        async fn save_setting(&self, library_id: &str, path: &str, tile_size: usize) -> TestResult {
            let body = json!({"display": {"wide": {"tileSize": tile_size}}});
            let response = self.client.send(Method::PUT, &setting_uri(library_id, path), Some(body)).await?;
            assert_eq!(response.status, StatusCode::OK, "{}", response.body);
            Ok(())
        }

        /// Sends `POST /entries/{command}`, and waits for its Operation to finish.
        async fn mutate(&self, command: &str, body: Value) -> TestResult {
            let response = self.client.send(Method::POST, &format!("/entries/{command}"), Some(body)).await?;
            assert_eq!(response.status, StatusCode::ACCEPTED, "{command}: {}", response.body);
            let id = response.body["operation"]["id"].as_str().ok_or("operation id")?;
            wait_operation(&self.client.fixture.server.state, id).await?;
            Ok(())
        }

        /// The folder settings as their Library, path, and tile size.
        async fn settings(&self) -> TestResult<Vec<(String, String, u64)>> {
            Ok(self
                .client
                .folder_settings()
                .await?
                .as_array()
                .ok_or("settings")?
                .iter()
                .map(|setting| {
                    (
                        setting["libraryId"].as_str().unwrap_or_default().to_string(),
                        setting["path"].as_str().unwrap_or_default().to_string(),
                        setting["display"]["wide"]["tileSize"].as_u64().unwrap_or_default(),
                    )
                })
                .collect())
        }

        async fn locations(&self) -> TestResult<Vec<(String, String)>> {
            let response = self.client.send(Method::GET, "/shelves", None).await?;
            let shelf = response.body["shelves"][0].clone();
            assert_eq!(shelf["name"], "s", "{}", response.body);
            Ok(shelf["scope"]["locations"]
                .as_array()
                .ok_or("locations")?
                .iter()
                .map(|location| {
                    (
                        location["libraryId"].as_str().unwrap_or_default().to_string(),
                        location["path"].as_str().unwrap_or_default().to_string(),
                    )
                })
                .collect())
        }
    }

    fn rows(values: &[(&str, &str, u64)]) -> Vec<(String, String, u64)> {
        values
            .iter()
            .map(|(library_id, path, tile_size)| (library_id.to_string(), path.to_string(), *tile_size))
            .collect()
    }

    fn places(values: &[(&str, &str)]) -> Vec<(String, String)> {
        values.iter().map(|(library_id, path)| (library_id.to_string(), path.to_string())).collect()
    }

    #[tokio::test]
    async fn settings_and_locations_follow_a_rename_and_a_move_within_a_library_test() -> TestResult {
        let at = [("photos", "/a"), ("photos", "/a/sub"), ("photos", "/ab")];
        let tree = Tree::new(&["a/sub/x.png", "ab/y.png", "into/z.png"], &at, &at).await?;

        tree.mutate(
            "move",
            json!({"sources": [{"libraryId": "photos", "path": "/a", "view": "folder"}], "destination": {"libraryId": "photos", "path": "/b"}}),
        )
        .await?;
        assert_eq!(tree.settings().await?, rows(&[("photos", "/ab", 3), ("photos", "/b", 1), ("photos", "/b/sub", 2)]));
        assert_eq!(tree.locations().await?, places(&[("photos", "/b"), ("photos", "/b/sub"), ("photos", "/ab")]));

        tree.mutate(
            "move",
            json!({"sources": [{"libraryId": "photos", "path": "/b", "view": "folder"}], "destination": {"libraryId": "photos", "folderPath": "/into"}}),
        )
        .await?;
        assert_eq!(
            tree.settings().await?,
            rows(&[("photos", "/ab", 3), ("photos", "/into/b", 1), ("photos", "/into/b/sub", 2)])
        );
        assert_eq!(tree.locations().await?, places(&[("photos", "/into/b"), ("photos", "/into/b/sub"), ("photos", "/ab")]));
        Ok(())
    }

    #[tokio::test]
    async fn settings_and_locations_follow_a_move_across_libraries_test() -> TestResult {
        let at = [("photos", "/a"), ("photos", "/a/sub"), ("photos", "/a/empty"), ("photos", "/a/pack.7z/dir")];
        let tree = Tree::new(&["a/sub/x.png"], &at, &at).await?;
        std::fs::create_dir_all(tree.photos.join("a/empty"))?;
        std::fs::copy(&tree.client.fixture.archive, tree.photos.join("a/pack.7z"))?;
        // Settings left at the destination by a folder removed outside Pxna do not apply to the folder moved there.
        tree.save_setting("videos", "/a/gone", 5).await?;

        tree.mutate(
            "move",
            json!({"sources": [{"libraryId": "photos", "path": "/a", "view": "folder"}], "destination": {"libraryId": "videos", "path": "/a"}}),
        )
        .await?;
        assert!(tree.videos.join("a/sub/x.png").is_file());
        assert_eq!(
            tree.settings().await?,
            rows(&[("videos", "/a", 1), ("videos", "/a/empty", 3), ("videos", "/a/pack.7z/dir", 4), ("videos", "/a/sub", 2)])
        );
        assert_eq!(
            tree.locations().await?,
            places(&[("videos", "/a"), ("videos", "/a/sub"), ("videos", "/a/empty"), ("videos", "/a/pack.7z/dir")])
        );
        Ok(())
    }

    #[tokio::test]
    async fn settings_and_locations_follow_a_move_of_several_folders_test() -> TestResult {
        let at = [("photos", "/a"), ("photos", "/b")];
        let tree = Tree::new(&["a/x.png", "b/y.png", "into/z.png"], &at, &at).await?;

        tree.mutate("move", json!({"sources": [{"libraryId": "photos", "path": "/a", "view": "folder"}, {"libraryId": "photos", "path": "/b", "view": "folder"}], "destination": {"libraryId": "photos", "folderPath": "/into"}})).await?;
        assert_eq!(tree.settings().await?, rows(&[("photos", "/into/a", 1), ("photos", "/into/b", 2)]));
        assert_eq!(tree.locations().await?, places(&[("photos", "/into/a"), ("photos", "/into/b")]));
        Ok(())
    }

    #[tokio::test]
    async fn a_folder_moved_into_an_existing_folder_leaves_its_settings_test() -> TestResult {
        for conflict_target_has_settings in [true, false] {
            let at = [("photos", "/src"), ("photos", "/src/sub")];
            let tree = Tree::new(&["src/sub/x.png", "src/y.png", "dst/z.png"], &at, &at).await?;
            if conflict_target_has_settings {
                tree.save_setting("photos", "/dst", 5).await?;
            }

            tree.mutate(
                "move",
                json!({"sources": [{"libraryId": "photos", "path": "/src", "view": "folder"}], "destination": {"libraryId": "photos", "path": "/dst"}, "conflict": "overwrite"}),
            )
            .await?;
            assert!(tree.photos.join("dst/sub/x.png").is_file() && !tree.photos.join("src").exists());
            let kept = if conflict_target_has_settings { 5 } else { 1 };
            assert_eq!(tree.settings().await?, rows(&[("photos", "/dst", kept), ("photos", "/dst/sub", 2)]));
            assert_eq!(tree.locations().await?, places(&[("photos", "/dst"), ("photos", "/dst/sub")]));
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_skipped_folder_keeps_its_settings_test() -> TestResult {
        let at = [("photos", "/a"), ("photos", "/b")];
        let tree = Tree::new(&["a/x.png", "b/y.png", "into/a/z.png"], &at, &at).await?;

        tree.mutate("move", json!({"sources": [{"libraryId": "photos", "path": "/a", "view": "folder"}, {"libraryId": "photos", "path": "/b", "view": "folder"}], "destination": {"libraryId": "photos", "folderPath": "/into"}, "conflict": "skip"}))
            .await?;
        assert!(tree.photos.join("a/x.png").is_file() && tree.photos.join("into/b/y.png").is_file());
        assert_eq!(tree.settings().await?, rows(&[("photos", "/a", 1), ("photos", "/into/b", 2)]));
        assert_eq!(tree.locations().await?, places(&[("photos", "/a"), ("photos", "/into/b")]));
        Ok(())
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_folder_left_by_a_failed_entry_keeps_its_settings_while_what_left_it_follows_test() -> TestResult {
        let at = [("photos", "/a"), ("photos", "/a/done"), ("photos", "/a/kept")];
        let tree = Tree::new(&["a/done/x.png", "a/kept/y.png"], &at, &at).await?;
        // A symbolic link cannot be traversed, so it fails and holds `kept` and `a` at the source.
        std::os::unix::fs::symlink("y.png", tree.photos.join("a/kept/link"))?;

        tree.mutate(
            "move",
            json!({"sources": [{"libraryId": "photos", "path": "/a", "view": "folder"}], "destination": {"libraryId": "videos", "path": "/a"}}),
        )
        .await?;
        assert!(tree.photos.join("a/kept").is_dir() && !tree.photos.join("a/done").exists());
        assert!(tree.videos.join("a/kept/y.png").is_file());
        assert_eq!(tree.settings().await?, rows(&[("photos", "/a", 1), ("photos", "/a/kept", 3), ("videos", "/a/done", 2)]));
        assert_eq!(tree.locations().await?, places(&[("photos", "/a"), ("videos", "/a/done"), ("photos", "/a/kept")]));
        Ok(())
    }

    #[tokio::test]
    async fn a_move_that_replaces_an_archive_drops_its_settings_and_keeps_its_locations_and_excluded_places_test() -> TestResult {
        // A file takes the place of one archive, and a folder moved entry by entry takes the place of another.
        let tree = Tree::new(
            &["new.7z", "pack.7z/x.png", "into/pack.7z"],
            &[
                ("photos", "/photos/a.7z/dir"),
                ("photos", "/into/pack.7z/inside"),
                ("photos", "/new.7z"),
                ("photos", "/pack.7z"),
            ],
            &[("photos", "/photos/a.7z"), ("photos", "/into/pack.7z"), ("photos", "/new.7z")],
        )
        .await?;
        std::fs::create_dir_all(tree.photos.join("other"))?;

        tree.mutate("move", json!({"sources": [{"libraryId": "photos", "path": "/new.7z", "view": "file"}], "destination": {"libraryId": "photos", "path": "/photos/a.7z"}, "conflict": "overwrite"}))
            .await?;
        tree.mutate(
            "move",
            json!({"sources": [{"libraryId": "photos", "path": "/pack.7z", "view": "folder"}, {"libraryId": "photos", "path": "/other", "view": "folder"}], "destination": {"libraryId": "photos", "folderPath": "/into"}, "conflict": "overwrite"}),
        )
        .await?;
        assert!(tree.photos.join("into/pack.7z/x.png").is_file());
        assert_eq!(tree.settings().await?, rows(&[("photos", "/into/pack.7z", 4), ("photos", "/photos/a.7z", 3)]));
        assert_eq!(
            tree.locations().await?,
            places(&[("photos", "/photos/a.7z"), ("photos", "/into/pack.7z"), ("photos", "/photos/a.7z")])
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_delete_removes_settings_and_keeps_locations_and_excluded_places_test() -> TestResult {
        let at = [("photos", "/a"), ("photos", "/a/sub"), ("photos", "/b"), ("photos", "/ab")];
        let tree = Tree::new(&["a/sub/x.png", "ab/y.png"], &at, &at).await?;
        std::fs::create_dir_all(tree.photos.join("b"))?;

        tree.mutate("delete", json!({"targets": [{"libraryId": "photos", "path": "/a", "view": "folder"}], "recursive": true}))
            .await?;
        tree.mutate("delete", json!({"targets": [{"libraryId": "photos", "path": "/b", "view": "folder"}]})).await?;
        assert_eq!(tree.settings().await?, rows(&[("photos", "/ab", 4)]));
        assert_eq!(tree.locations().await?, places(&at));
        Ok(())
    }

    #[tokio::test]
    async fn the_timeline_layout_is_refused_in_a_shelf_and_a_type_is_required_test() -> TestResult {
        let client = Client::new().await?;
        for view in ["wide", "narrow"] {
            let mut body = shelf("t");
            body["display"] = json!({ view: {"view": "timeline"} });
            let response = client.send(Method::POST, "/shelves", Some(body)).await?;
            assert_eq!(
                (response.status, response.body["code"].as_str()),
                (StatusCode::BAD_REQUEST, Some("InvalidRequest")),
                "{view}"
            );
        }
        let mut untyped = shelf("untyped");
        untyped.as_object_mut().ok_or("object")?.remove("type");
        assert!(client.send(Method::POST, "/shelves", Some(untyped)).await?.status.is_client_error());
        let mut unknown = shelf("unknown");
        unknown["type"] = json!("calendar");
        assert!(client.send(Method::POST, "/shelves", Some(unknown)).await?.status.is_client_error());
        assert_eq!(names(&client.shelves().await?), ["Timeline"], "nothing refused is saved");
        Ok(())
    }

    #[tokio::test]
    async fn a_listing_leaves_out_the_excluded_places_of_a_shelf_scope_test() -> TestResult {
        let tree = Tree::new(&["a/one.png", "a/cache/two.png", "b/three.png"], &[], &[("photos", "/")]).await?;
        let scope = json!({"locations": [place("photos", "/a"), place("photos", "/b")], "excludePatterns": ["**/a/cache/**"], "recursive": true});
        let listed = tree.client.send(Method::POST, "/entries", Some(json!({"scope": scope}))).await?;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
        let found = listed.body["items"]
            .as_array()
            .ok_or("items")?
            .iter()
            .filter_map(|item| item["entry"]["path"].as_str())
            .collect::<Vec<_>>();
        assert_eq!(found, ["/a/one.png", "/b/three.png"]);
        assert_eq!(listed.body["page"]["totalCount"], 2);

        let months = tree.client.send(Method::POST, "/entries/months", Some(json!({"scope": scope}))).await?;
        assert_eq!(months.status, StatusCode::OK, "{}", months.body);
        let total: u64 = months.body["months"].as_array().ok_or("months")?.iter().filter_map(|month| month["count"].as_u64()).sum();
        assert!(total <= 2, "the months count none of the excluded place: {}", months.body);

        let bad = json!({"locations": [place("photos", "/")], "excludePatterns": ["["]});
        for path in ["/entries", "/entries/months"] {
            let response = tree.client.send(Method::POST, path, Some(json!({"scope": bad}))).await?;
            assert_eq!(response.status, StatusCode::BAD_REQUEST, "{path}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn requests_from_a_cookie_session_require_the_same_origin_test() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        let router = router(&fixture);
        assert_eq!(send(&router, Method::GET, "/api/v1/shelves", &[], None).await?.status, StatusCode::UNAUTHORIZED);
        assert_eq!(send(&router, Method::GET, "/api/v1/folder-settings", &[], None).await?.status, StatusCode::UNAUTHORIZED);
        let setup = send(&router, Method::POST, "/api/v1/setup", &[], credentials("owner", "password1", "cookie")).await?;
        let cookie = cookie(&setup)?;
        let same = [("cookie", cookie.as_str()), ("origin", "http://localhost")];
        let missing = [("cookie", cookie.as_str())];
        let foreign = [("cookie", cookie.as_str()), ("origin", "http://evil.example")];

        let shelves = send(&router, Method::GET, "/api/v1/shelves", &same, None).await?;
        assert_eq!(shelves.status, StatusCode::OK);
        let id = shelves.body["shelves"][0]["id"].as_str().ok_or("id")?.to_string();
        assert_eq!(send(&router, Method::GET, "/api/v1/folder-settings", &same, None).await?.status, StatusCode::OK);

        let setting = json!({"display": {}});
        let setting_path = format!("/api/v1{}", setting_uri("photos", "/photos"));
        let operations = [
            (Method::POST, "/api/v1/shelves".to_string(), Some(shelf("new")), StatusCode::CREATED),
            (Method::PUT, format!("/api/v1/shelves/{id}"), Some(shelf("replaced")), StatusCode::OK),
            (Method::PUT, "/api/v1/shelves/order".to_string(), Some(json!({"ids": []})), StatusCode::BAD_REQUEST),
            (Method::DELETE, format!("/api/v1/shelves/{id}"), None, StatusCode::NO_CONTENT),
            (Method::PUT, setting_path.clone(), Some(setting), StatusCode::OK),
            (Method::DELETE, setting_path, None, StatusCode::NO_CONTENT),
        ];
        for (method, path, body, answer) in operations {
            for headers in [&missing[..], &foreign[..]] {
                let response = send(&router, method.clone(), &path, headers, body.clone()).await?;
                assert_eq!(response.status, StatusCode::FORBIDDEN, "{method} {path}");
            }
            let response = send(&router, method.clone(), &path, &same, body).await?;
            assert_eq!(response.status, answer, "{method} {path}: {}", response.body);
        }
        Ok(())
    }
}
