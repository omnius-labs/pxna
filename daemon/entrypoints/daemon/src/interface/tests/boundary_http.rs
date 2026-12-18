//! Responses of the HTTP interface that must not change while generated models leave the daemon's use cases.
//!
//! Volatile values (times, identifiers, directory sizes) are replaced before the bodies are compared.

use http::{Method, StatusCode};
use omnius_pxna_engine::service::ArchiveOptions;
use serde_json::{Value, json};
use testresult::TestResult;

use crate::interface::test_support::{Fixture, HttpResponse, bearer, binary, credentials, fixture, router, send};

struct Client {
    fixture: Fixture,
    router: axum::Router,
    bearer: String,
}

impl Client {
    async fn start() -> TestResult<Self> {
        let fixture = fixture(ArchiveOptions::default()).await?;
        let router = router(&fixture);
        let setup = send(&router, Method::POST, "/api/v1/setup", &[], credentials("owner", "password1", "bearer")).await?;
        let bearer = bearer(&setup)?;
        Ok(Self { fixture, router, bearer })
    }

    fn root(&self) -> std::path::PathBuf {
        self.fixture.state().conf.libraries[0].path.clone()
    }

    async fn call(&self, method: Method, uri: &str, body: Option<Value>) -> TestResult<HttpResponse> {
        send(&self.router, method, uri, &[("authorization", self.bearer.as_str())], body).await
    }

    async fn body(&self, method: Method, uri: &str, body: Option<Value>) -> TestResult<(StatusCode, Value)> {
        let response = self.call(method, uri, body).await?;
        Ok((response.status, Normalize::value(response.body)))
    }

    async fn accepted(&self, method: Method, uri: &str, body: Value) -> TestResult<(StatusCode, Value, String)> {
        let response = self.call(method, uri, Some(body)).await?;
        let id = response.body["operation"]["id"].as_str().ok_or("missing operation id")?.to_string();
        Ok((response.status, Normalize::value(response.body), id))
    }

    async fn finished(&self, id: &str) -> TestResult<Value> {
        for _ in 0..200 {
            let polled = self.call(Method::GET, &format!("/api/v1/operations/{id}"), None).await?;
            if !matches!(polled.body["operation"]["status"].as_str(), Some("pending" | "running")) {
                return Ok(Normalize::value(polled.body));
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        Err("the operation did not finish".into())
    }
}

struct Normalize;

impl Normalize {
    fn value(mut value: Value) -> Value {
        Self::walk(&mut value);
        value
    }

    fn walk(value: &mut Value) {
        match value {
            Value::Object(map) => {
                if map.get("kind").and_then(Value::as_str) == Some("folder")
                    && let Some(metadata) = map.get_mut("metadata").and_then(Value::as_object_mut)
                {
                    metadata.remove("size");
                }
                for (key, child) in map.iter_mut() {
                    match key.as_str() {
                        "accessedAt" | "createdAt" | "modifiedAt" | "finishedAt" | "expiresAt" => *child = json!("<time>"),
                        "requestId" | "snapshot" => *child = json!("<id>"),
                        "id" if child.as_str().is_some_and(|id| id.len() > 16) => *child = json!("<id>"),
                        _ => Self::walk(child),
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(Self::walk),
            _ => {}
        }
    }
}

const TIME: &str = "<time>";

/// Bodies that the interface is expected to produce.
struct Expect;

impl Expect {
    fn problem(status: u16, title: &str, code: &str, detail: &str) -> Value {
        json!({"code": code, "detail": detail, "requestId": "<id>", "status": status, "title": title, "type": "about:blank"})
    }

    fn metadata(size: u64) -> Value {
        json!({"accessedAt": TIME, "createdAt": TIME, "modifiedAt": TIME, "readonly": false, "size": size})
    }
}

#[tokio::test]
async fn boundary_http_entries_keep_present_and_omitted_fields_test() -> TestResult {
    let client = Client::start().await?;
    let get = |path: &str| format!("/api/v1/libraries/photos/entries/metadata?path={path}");

    let (status, body) = client.body(Method::GET, &get("/photos/notes.txt"), None).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"entry": {"file": {"archive": false}, "kind": "file", "metadata": Expect::metadata(5), "name": "notes.txt", "path": "/photos/notes.txt"}})
    );

    let (_, body) = client.body(Method::GET, &get("/photos"), None).await?;
    assert_eq!(body["entry"]["folder"], json!({}), "a folder omits hasChildren until it is probed");
    assert_eq!(body["entry"]["kind"], "folder");
    assert!(body["entry"].get("file").is_none() && body["entry"].get("link").is_none());

    let (_, body) = client.body(Method::GET, &get("/photos/a.7z"), None).await?;
    assert_eq!(body["entry"]["file"], json!({"archive": true}));

    let (_, body) = client.body(Method::GET, &get("/photos/a.7z/dir/x.png"), None).await?;
    assert_eq!(
        body,
        json!({"entry": {"file": {"archive": false}, "kind": "file", "metadata": {"contentType": "image/png", "readonly": true, "size": 5}, "name": "x.png", "path": "/photos/a.7z/dir/x.png"}}),
        "an entry in an archive omits times, reports readonly and joins the archive path"
    );

    let (status, body) = client.body(Method::GET, "/api/v1/libraries/photos", None).await?;
    assert_eq!((status, body), (StatusCode::OK, json!({"library": {"id": "photos", "name": "Photos", "readonly": false}})));
    let (_, body) = client.body(Method::GET, "/api/v1/libraries", None).await?;
    assert_eq!(body["libraries"].as_array().map(Vec::len), Some(2));

    let (_, body) = client.body(Method::GET, "/api/v1/libraries/photos/entries/child-probe?path=/photos", None).await?;
    assert!(
        body.get("hasChildren").is_some_and(|value| value.is_boolean() || value.is_null()),
        "the answer is a boolean or an explicit null"
    );
    assert!(body["maxAgeMs"].is_u64());
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn boundary_http_links_report_their_targets_inside_the_library_only_test() -> TestResult {
    let client = Client::start().await?;
    let root = client.root();
    std::os::unix::fs::symlink("notes.txt", root.join("photos/inside"))?;
    std::os::unix::fs::symlink("missing", root.join("photos/broken"))?;

    let (_, body) = client.body(Method::GET, "/api/v1/libraries/photos/entries/metadata?path=/photos/inside", None).await?;
    assert_eq!(body["entry"]["file"], json!({"archive": false}), "an entry read through a link is the target");

    let page = json!({"scope": {"locations": [{"libraryId": "photos", "path": "/photos"}]}, "page": {"kind": "offset", "limit": 10}});
    let (_, body) = client.body(Method::POST, "/api/v1/entries", Some(page)).await?;
    let links = body["items"]
        .as_array()
        .ok_or("missing items")?
        .iter()
        .filter(|item| item["entry"]["kind"] == "link")
        .map(|item| (item["entry"]["path"].clone(), item["entry"]["link"].clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        links,
        [
            (json!("/photos/broken"), json!({"targetKind": null, "targetPath": null})),
            (json!("/photos/inside"), json!({"targetKind": "file", "targetPath": "/photos/notes.txt"})),
        ]
    );
    Ok(())
}

#[tokio::test]
async fn boundary_http_errors_are_problems_with_the_same_codes_test() -> TestResult {
    let client = Client::start().await?;
    let cases = [
        (
            "/api/v1/libraries/photos/entries/metadata?path=/photos/none",
            404,
            "Not Found",
            "NotFound",
            "entry not found: /photos/none",
        ),
        ("/api/v1/libraries/zzz/entries/metadata?path=/", 404, "Not Found", "NotFound", "library not found: zzz"),
        (
            "/api/v1/libraries/photos/entries/metadata?path=/../x",
            400,
            "Bad Request",
            "InvalidRequest",
            "path escapes the library root: \"/../x\"",
        ),
    ];
    for (uri, status, title, code, detail) in cases {
        let (actual, body) = client.body(Method::GET, uri, None).await?;
        assert_eq!((actual.as_u16(), body), (status, Expect::problem(status, title, code, detail)), "{uri}");
    }

    let nothing = json!({"sources": [{"libraryId": "videos", "path": "/x.txt", "view": "file"}], "destination": {"libraryId": "photos", "path": "/moved.txt"}});
    let (status, body) = client.body(Method::POST, "/api/v1/entries/move", Some(nothing)).await?;
    assert_eq!(
        (status, body),
        (StatusCode::FORBIDDEN, Expect::problem(403, "Forbidden", "Forbidden", "library is readonly"))
    );

    let folder = json!({"targets": [{"libraryId": "photos", "path": "/photos", "view": "folder"}], "recursive": false});
    let (status, body) = client.body(Method::POST, "/api/v1/entries/delete", Some(folder)).await?;
    assert_eq!(
        (status, body),
        (
            StatusCode::BAD_REQUEST,
            Expect::problem(400, "Bad Request", "InvalidRequest", "folder is not empty; recursive=true is required")
        )
    );

    let missing_field = json!({"entries": [{"libraryId": "photos", "path": "/photos/notes.txt", "view": "file"}]});
    let (status, body) = client.body(Method::POST, "/api/v1/entries/metadata", Some(missing_field)).await?;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "InvalidRequest");

    let ended = client.call(Method::DELETE, "/api/v1/auth/session", None).await?;
    assert_eq!(ended.status, StatusCode::NO_CONTENT);
    let (status, body) = client.body(Method::GET, "/api/v1/libraries", None).await?;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNAUTHORIZED,
            Expect::problem(401, "Unauthorized", "Unauthorized", "Authentication is required.")
        )
    );
    Ok(())
}

#[tokio::test]
async fn boundary_http_pages_keep_their_shape_and_cursor_rules_test() -> TestResult {
    let client = Client::start().await?;
    let scope = json!({"locations": [{"libraryId": "photos", "path": "/photos"}]});

    let (status, body) = client
        .body(Method::POST, "/api/v1/entries", Some(json!({"scope": scope, "page": {"kind": "offset", "limit": 2}})))
        .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["page"], json!({"kind": "offset", "offset": 0, "snapshot": "<id>", "totalCount": 3}));
    assert_eq!(body["warnings"], json!({"cutOffLocations": [], "missingLocations": [], "walkedLocations": []}));
    let names = |body: &Value| {
        body["items"]
            .as_array()
            .map(|items| items.iter().map(|item| item["entry"]["name"].clone()).collect::<Vec<_>>())
    };
    assert_eq!(names(&body), Some(vec![json!("a.7z"), json!("notes.txt")]));

    let second = json!({"scope": scope, "page": {"kind": "offset", "limit": 2, "offset": 2}});
    let (_, body) = client.body(Method::POST, "/api/v1/entries", Some(second)).await?;
    assert_eq!((body["page"]["offset"].clone(), names(&body)), (json!(2), Some(vec![json!("outer.7z")])));

    let summary = json!({"scope": scope, "options": {"fields": "summary"}, "page": {"kind": "offset", "limit": 2}});
    let (_, body) = client.body(Method::POST, "/api/v1/entries", Some(summary)).await?;
    assert_eq!(
        body["summaries"],
        json!([
            {"libraryId": "photos", "summary": {"archive": true, "kind": "file", "name": "a.7z", "path": "/photos/a.7z"}},
            {"libraryId": "photos", "summary": {"archive": false, "kind": "file", "name": "notes.txt", "path": "/photos/notes.txt"}},
        ])
    );
    assert!(body.get("items").is_none());

    let cursor = json!({"scope": scope, "sort": "timeline_date", "page": {"kind": "cursor", "limit": 3}});
    let (status, body) = client.body(Method::POST, "/api/v1/entries", Some(cursor)).await?;
    assert_eq!(
        (status, body["items"].clone(), body["page"].clone()),
        (StatusCode::OK, json!([]), json!({"kind": "cursor"}))
    );

    let wrong = json!({"scope": scope, "page": {"kind": "cursor", "limit": 3}});
    let (status, body) = client.body(Method::POST, "/api/v1/entries", Some(wrong)).await?;
    assert_eq!(
        (status, body),
        (
            StatusCode::BAD_REQUEST,
            Expect::problem(400, "Bad Request", "InvalidRequest", "a page is a cursor page only with sort=timeline_date")
        )
    );
    let (_, body) = client.body(Method::POST, "/api/v1/entries/months", Some(json!({"scope": scope}))).await?;
    assert_eq!(body, json!({"months": []}));
    Ok(())
}

#[tokio::test]
async fn boundary_http_operations_report_destinations_skips_and_partial_failures_test() -> TestResult {
    let client = Client::start().await?;
    let root = client.root();
    std::fs::create_dir_all(root.join("src/sub"))?;
    std::fs::write(root.join("src/a.txt"), b"a")?;
    std::fs::write(root.join("src/b.txt"), b"b")?;
    std::fs::write(root.join("src/sub/c.txt"), b"c")?;
    std::fs::create_dir_all(root.join("dst"))?;
    std::fs::write(root.join("dst/a.txt"), b"old")?;
    let file = |path: &str| json!({"libraryId": "photos", "path": path, "view": "file"});
    let into = |folder: &str| json!({"libraryId": "photos", "folderPath": folder});

    let renamed = json!({"sources": [file("/src/a.txt"), {"libraryId": "photos", "path": "/src/sub", "view": "folder"}], "destination": into("/dst"), "conflict": "rename"});
    let (status, accepted, id) = client.accepted(Method::POST, "/api/v1/entries/copy", renamed).await?;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(accepted["operation"]["status"], "pending");
    let done = client.finished(&id).await?;
    let operation = &done["operation"];
    assert_eq!(
        (operation["status"].clone(), operation["processedCount"].clone(), operation["skippedCount"].clone()),
        (json!("succeeded"), json!(3), json!(0))
    );
    assert_eq!(operation["destinationLibraryId"], "photos");
    let destinations = operation["resultEntries"]
        .as_array()
        .ok_or("missing result entries")?
        .iter()
        .map(|entry| entry["path"].clone())
        .collect::<Vec<_>>();
    assert_eq!(destinations, [json!("/dst/a (1).txt"), json!("/dst/sub")], "a conflicting name gets the next free suffix");
    assert_eq!(std::fs::read(root.join("dst/a (1).txt"))?, b"a");

    let skip = json!({"sources": [file("/src/a.txt")], "destination": into("/dst"), "conflict": "skip"});
    let (_, _, id) = client.accepted(Method::POST, "/api/v1/entries/copy", skip).await?;
    let done = client.finished(&id).await?;
    assert_eq!(
        (
            done["operation"]["status"].clone(),
            done["operation"]["processedCount"].clone(),
            done["operation"]["skippedCount"].clone()
        ),
        (json!("succeeded"), json!(0), json!(1))
    );
    assert_eq!(done["operation"]["resultEntries"], json!([]));

    std::fs::write(root.join("dst/b.txt"), b"old")?;
    let failing = json!({"sources": [file("/src/a.txt"), file("/src/b.txt")], "destination": into("/dst")});
    let (_, _, id) = client.accepted(Method::POST, "/api/v1/entries/copy", failing).await?;
    let done = client.finished(&id).await?;
    let operation = &done["operation"];
    assert_eq!((operation["status"].clone(), operation["processedCount"].clone()), (json!("failed"), json!(0)));
    let failures = operation["failedEntries"].as_array().ok_or("failedEntries is missing")?;
    assert_eq!(
        failures.iter().map(|failure| (failure["kind"].clone(), failure["path"].clone())).collect::<Vec<_>>(),
        [(json!("Conflict"), json!("/src/a.txt")), (json!("Conflict"), json!("/src/b.txt"))]
    );
    assert!(failures.iter().all(|failure| failure.get("message").is_none()), "a Conflict carries no message");

    // A folder that already stands there keeps the message the daemon has always given for it.
    let folder_copy = json!({"sources": [{"libraryId": "photos", "path": "/src/sub", "view": "folder"}], "destination": into("/dst")});
    let (_, _, id) = client.accepted(Method::POST, "/api/v1/entries/copy", folder_copy).await?;
    let done = client.finished(&id).await?;
    let failures = done["operation"]["failedEntries"].as_array().ok_or("failedEntries is missing")?;
    assert_eq!(failures.len(), 1);
    assert_eq!(
        (failures[0]["kind"].clone(), failures[0]["message"].clone()),
        (json!("Conflict"), json!("destination already exists"))
    );

    let moved = json!({"sources": [file("/src/b.txt")], "destination": {"libraryId": "photos", "path": "/moved.txt"}});
    let (status, body) = client.body(Method::POST, "/api/v1/entries/move", Some(moved)).await?;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(body["operation"]["status"], "succeeded", "one rename within a Library is finished before the response");
    assert_eq!(body["operation"]["resultEntries"][0]["path"], "/moved.txt");

    let delete = json!({"targets": [{"libraryId": "photos", "path": "/dst", "view": "folder"}], "recursive": true});
    let (_, _, id) = client.accepted(Method::POST, "/api/v1/entries/delete", delete).await?;
    let done = client.finished(&id).await?;
    assert_eq!(
        (done["operation"]["status"].clone(), done["operation"]["processedCount"].clone()),
        (json!("succeeded"), json!(6))
    );
    assert!(done["operation"].get("resultEntries").is_none() && !root.join("dst").exists());
    Ok(())
}

#[tokio::test]
async fn boundary_http_uploads_check_offsets_and_report_progress_test() -> TestResult {
    let client = Client::start().await?;
    let (status, body) = client
        .body(Method::POST, "/api/v1/libraries/photos/uploads", Some(json!({"path": "/up.bin", "size": 4})))
        .await?;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        body,
        json!({"upload": {"committedSize": 0, "expiresAt": TIME, "id": "<id>", "path": "/up.bin", "size": 4, "status": "active"}})
    );
    let created = client.call(Method::GET, "/api/v1/libraries/photos/uploads/unknown", None).await?;
    assert_eq!(created.status, StatusCode::NOT_FOUND);

    let id = {
        let created = client
            .call(Method::POST, "/api/v1/libraries/photos/uploads", Some(json!({"path": "/up2.bin", "size": 4})))
            .await?;
        created.body["upload"]["id"].as_str().ok_or("missing upload id")?.to_string()
    };
    let base = format!("/api/v1/libraries/photos/uploads/{id}");
    let put = |offset: u64, bytes: &'static [u8]| {
        let uri = format!("{base}/content?offset={offset}");
        let (router, bearer) = (&client.router, &client.bearer);
        async move { binary(router, &uri, bearer, bytes.to_vec()).await }
    };
    assert_eq!(put(1, b"ab").await?.status, StatusCode::CONFLICT, "a chunk must start at the committed size");
    assert_eq!(put(0, b"ab").await?.status, StatusCode::NO_CONTENT);
    let (_, body) = client.body(Method::GET, &base, None).await?;
    assert_eq!(body["upload"]["committedSize"], 2);
    let (status, body) = client.body(Method::POST, &format!("{base}/commit"), None).await?;
    assert_eq!(
        (status, body),
        (
            StatusCode::BAD_REQUEST,
            Expect::problem(400, "Bad Request", "InvalidRequest", "committedSize does not match size")
        )
    );
    assert_eq!(put(2, b"cde").await?.status, StatusCode::BAD_REQUEST, "a chunk cannot pass the declared size");
    assert_eq!(put(2, b"cd").await?.status, StatusCode::NO_CONTENT);
    let committed = client.call(Method::POST, &format!("{base}/commit"), None).await?;
    assert_eq!(committed.status, StatusCode::CREATED);
    assert_eq!(std::fs::read(client.root().join("up2.bin"))?, b"abcd");
    Ok(())
}
