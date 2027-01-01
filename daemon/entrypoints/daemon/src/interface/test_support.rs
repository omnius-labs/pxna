//! Fixtures and HTTP helpers shared by the tests of the interface and its handlers.

pub(crate) use support::*;

#[cfg(test)]
mod support {

    use std::{path::Path, sync::Arc};

    use axum::body::Body;
    use headers::Host;
    use http::{HeaderMap, Method, StatusCode};
    use jiff::Timestamp;
    use serde_json::{Value, json};
    use testresult::TestResult;
    use tower::ServiceExt as _;

    use omnius_pxna_engine::service::library::{
        LibraryConfig,
        mutation::{DeleteRequest, TransferRequest},
    };
    use omnius_pxna_engine::{
        model::{Session, SessionTransport, User, UserRole},
        service::storage::ArchiveOptions,
    };

    use crate::usecase::operation::{OperationState, OperationStatus};
    use crate::{
        config::{CoreConfig, DaemonConfig, LoggingConfig, StorageConfig, WebConfig},
        interface::{ApiServer, convert::FromWire, session::Claims},
        prelude::*,
        state::DaemonState,
    };

    /// The `EntryRef` values of `items` in `library`, each a path and whether it is named as a folder.
    pub(crate) fn entry_refs(library: &str, items: &[(&str, bool)]) -> Value {
        items
            .iter()
            .map(|(path, folder)| json!({"libraryId": library, "path": path, "view": if *folder { "folder" } else { "file" }}))
            .collect()
    }

    /// A copy or move of `sources` in `library` to `destination`, which names its Library and `path` or `folderPath`.
    pub(crate) fn transfer(library: &str, sources: &[(&str, bool)], destination: Value, conflict: Option<&str>) -> TestResult<TransferRequest> {
        let mut body = json!({"sources": entry_refs(library, sources), "destination": destination});
        if let Some(conflict) = conflict {
            body["conflict"] = conflict.into();
        }
        Ok(FromWire::transfer(&serde_json::from_value(body)?))
    }

    /// A deletion of `targets` in `library`.
    pub(crate) fn deletion(library: &str, targets: &[(&str, bool)], recursive: bool) -> TestResult<DeleteRequest> {
        Ok(FromWire::delete(&serde_json::from_value(
            json!({"targets": entry_refs(library, targets), "recursive": recursive}),
        )?))
    }

    /// The user and session that a test calling a handler directly passes as already authenticated.
    pub(crate) fn claims() -> Claims {
        let now = Timestamp::now();
        Claims {
            user: User {
                id: "usr_test".to_string(),
                username: "owner".to_string(),
                role: UserRole::Owner,
                created_at: now,
                updated_at: now,
            },
            session: Session {
                id: "ses_test".to_string(),
                user_id: "usr_test".to_string(),
                transport: SessionTransport::Cookie,
                created_at: now,
                expires_at: now,
                last_seen_at: None,
            },
        }
    }

    pub(crate) struct HttpResponse {
        pub(crate) status: StatusCode,
        pub(crate) headers: HeaderMap,
        pub(crate) body: Value,
        pub(crate) bytes: Vec<u8>,
    }

    impl HttpResponse {
        pub(crate) fn set_cookie(&self) -> Option<&str> {
            self.headers.get(http::header::SET_COOKIE)?.to_str().ok()
        }

        pub(crate) fn header(&self, name: &str) -> Option<&str> {
            self.headers.get(name)?.to_str().ok()
        }
    }

    pub(crate) fn router(fixture: &Fixture) -> axum::Router {
        ApiServer::router(fixture.server.state.clone())
    }

    /// Replaces the update service before a router shares the state, so that a test can pick the distribution and the API.
    pub(crate) fn set_update(fixture: &mut Fixture, update: crate::usecase::update::UpdateService) {
        let state = Arc::get_mut(&mut fixture.server.state).expect("the state is shared");
        state.update = Arc::new(update);
    }

    /// Runs the update check of the fixture's daemon once, against the API its service points at.
    pub(crate) async fn check_for_updates(fixture: &Fixture) -> TestResult {
        fixture.server.state.update.check().await?;
        Ok(())
    }

    pub(crate) async fn send(router: &axum::Router, method: Method, uri: &str, headers: &[(&str, &str)], body: Option<Value>) -> TestResult<HttpResponse> {
        let mut request = http::Request::builder().method(method).uri(uri).header(http::header::HOST, "localhost");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = match body {
            Some(body) => request
                .header(http::header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(&body)?))?,
            None => request.body(Body::empty())?,
        };

        let response = router.clone().oneshot(request).await?;
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
        // An image body is not JSON. It becomes `Null` here and is read from `bytes`.
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Ok(HttpResponse {
            status,
            headers,
            body,
            bytes: bytes.to_vec(),
        })
    }

    pub(crate) fn credentials(username: &str, password: &str, transport: &str) -> Option<Value> {
        Some(json!({ "username": username, "password": password, "sessionTransport": transport }))
    }

    /// The `name=value` part of `Set-Cookie`, as a request sends it in `Cookie`.
    pub(crate) fn cookie(response: &HttpResponse) -> TestResult<String> {
        let set_cookie = response.set_cookie().ok_or("Set-Cookie is missing")?;
        Ok(set_cookie.split(';').next().ok_or("empty Set-Cookie")?.to_string())
    }

    pub(crate) fn bearer(response: &HttpResponse) -> TestResult<String> {
        let token = response.body["accessToken"].as_str().ok_or("accessToken is missing")?;
        Ok(format!("Bearer {token}"))
    }

    /// Creates the first user and returns its bearer token.
    pub(crate) async fn login(router: &axum::Router) -> TestResult<String> {
        let setup = send(router, Method::POST, "/api/v1/setup", &[], credentials("owner", "password1", "bearer")).await?;
        bearer(&setup)
    }

    /// Runs a full aggregation of `library`, and waits until the index answers a listing with a condition, which it does not before its file has been checked.
    pub(crate) async fn aggregate(router: &axum::Router, token: &str, library: &str) -> TestResult {
        let auth = [("authorization", token)];
        let scan = send(router, Method::POST, "/api/v1/timeline/scans", &auth, Some(json!({"libraryIds": [library]}))).await?;
        assert_eq!(scan.status, StatusCode::ACCEPTED, "{}", scan.body);
        let listing = json!({
            "scope": {"locations": [{"libraryId": library, "path": "/"}], "recursive": true, "insideArchives": false},
            "filter": {"query": "x"},
            "page": {"kind": "offset", "limit": 1},
        });
        // Waits by elapsed time: a Windows runner scans archives far slower and rounds short sleeps up.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
        while tokio::time::Instant::now() < deadline {
            let status = send(router, Method::GET, &format!("/api/v1/timeline/status?libraryIds={library}"), &auth, None).await?;
            let status = &status.body["libraries"][0];
            if status["running"] == false && status.get("completedAt").is_some() {
                let listed = send(router, Method::POST, "/api/v1/entries", &auth, Some(listing.clone())).await?;
                if listed.body["warnings"]["walkedLocations"] == json!([]) {
                    return Ok(());
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        Err(format!("the index of {library} does not answer").into())
    }

    pub(crate) fn write_7z(path: &Path, entries: &[(&str, &[u8])]) -> TestResult {
        let mut writer = sevenz_rust2::ArchiveWriter::create(path)?;
        for (name, content) in entries {
            writer.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(std::io::Cursor::new(content.to_vec())))?;
        }
        writer.finish()?;
        Ok(())
    }

    pub(crate) struct Fixture {
        pub(crate) _dir: tempfile::TempDir,
        pub(crate) server: ApiServer,
    }

    pub(crate) async fn fixture(options: ArchiveOptions) -> TestResult<Fixture> {
        fixture_with_web(options, None).await
    }

    pub(crate) async fn fixture_with_web(options: ArchiveOptions, web_dir: Option<std::path::PathBuf>) -> TestResult<Fixture> {
        fixture_with_clock(options, web_dir, Arc::new(omnius_core_base::clock::ClockUtc)).await
    }

    pub(crate) async fn fixture_with_clock(
        options: ArchiveOptions,
        web_dir: Option<std::path::PathBuf>,
        clock: Arc<dyn omnius_core_base::clock::Clock + Send + Sync>,
    ) -> TestResult<Fixture> {
        fixture_with_thumbnail(options, web_dir, clock, Default::default()).await
    }

    pub(crate) async fn fixture_with_thumbnail(
        options: ArchiveOptions,
        web_dir: Option<std::path::PathBuf>,
        clock: Arc<dyn omnius_core_base::clock::Clock + Send + Sync>,
        thumbnail: omnius_pxna_engine::service::thumbnail::ThumbnailOptions,
    ) -> TestResult<Fixture> {
        fixture_with_listing(options, web_dir, clock, thumbnail, Default::default()).await
    }

    pub(crate) async fn fixture_with_listing(
        options: ArchiveOptions,
        web_dir: Option<std::path::PathBuf>,
        clock: Arc<dyn omnius_core_base::clock::Clock + Send + Sync>,
        thumbnail: omnius_pxna_engine::service::thumbnail::ThumbnailOptions,
        listing: omnius_pxna_engine::service::listing::ListingConfig,
    ) -> TestResult<Fixture> {
        let dir = tempfile::tempdir()?;
        let library = dir.path().join("library");
        std::fs::create_dir_all(library.join("photos"))?;
        let archive = library.join("photos/a.7z");
        write_7z(&archive, &[("dir/x.png", b"pixel"), ("y.txt", b"y")])?;
        let inner = dir.path().join("inner.7z");
        write_7z(&inner, &[("x.png", b"inner pixel")])?;
        write_7z(&library.join("photos/outer.7z"), &[("inner.7z", &std::fs::read(&inner)?)])?;
        std::fs::write(library.join("photos/notes.txt"), b"plain")?;
        let videos = dir.path().join("videos");
        std::fs::create_dir_all(&videos)?;

        let conf = DaemonConfig {
            distribution: crate::distribution::Distribution::Source,
            update: crate::usecase::update::UpdateConfig::default(),
            core: CoreConfig {
                state_dir: dir.path().join("state"),
                listen_addr: "127.0.0.1:0".to_string(),
            },
            logging: LoggingConfig {
                level: "info".to_string(),
                json: false,
                file: None,
                performance: false,
            },
            libraries: vec![
                LibraryConfig {
                    id: "photos".to_string(),
                    name: "Photos".to_string(),
                    path: library,
                    readonly: false,
                },
                LibraryConfig {
                    id: "videos".to_string(),
                    name: "Videos".to_string(),
                    path: videos,
                    readonly: true,
                },
            ],
            storage: StorageConfig { archive: options },
            listing,
            timeline: Default::default(),
            thumbnail,
            scheduler: Default::default(),
            media: Default::default(),
            video: Default::default(),
            web: WebConfig {
                dir: web_dir,
                insecure_cookie: false,
            },
        };
        let state = Arc::new(DaemonState::new_with_clock(conf, clock).await?);
        Ok(Fixture {
            _dir: dir,
            server: ApiServer { state },
        })
    }

    pub(crate) async fn binary(router: &axum::Router, uri: &str, bearer: &str, bytes: Vec<u8>) -> TestResult<HttpResponse> {
        binary_with(router, Method::PUT, uri, bearer, bytes).await
    }

    pub(crate) async fn binary_with(router: &axum::Router, method: Method, uri: &str, bearer: &str, bytes: Vec<u8>) -> TestResult<HttpResponse> {
        let request = http::Request::builder()
            .method(method)
            .uri(uri)
            .header(http::header::HOST, "localhost")
            .header(http::header::AUTHORIZATION, bearer)
            .header(http::header::CONTENT_TYPE, "application/octet-stream")
            .body(Body::from(bytes))?;
        let response = router.clone().oneshot(request).await?;
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await?.to_vec();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Ok(HttpResponse { status, headers, bytes, body })
    }

    pub(crate) async fn wait_operation(state: &DaemonState, id: &str) -> TestResult<OperationState> {
        Ok(tokio::time::timeout(std::time::Duration::from_secs(60), async {
            loop {
                let operation = state.operations.get(id)?;
                if !matches!(operation.status, OperationStatus::Pending | OperationStatus::Running) {
                    return Ok::<_, Error>(operation);
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await??)
    }

    pub(crate) fn host() -> Host {
        Host::from(http::uri::Authority::from_static("localhost"))
    }
}
