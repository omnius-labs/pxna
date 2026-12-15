//! That metadata writes wait behind earlier Library changes in their observer's queue (Library Mutation Design §5).

use std::time::Duration;

use http::{Method, StatusCode};
use omnius_pxna_engine::service::ArchiveOptions;
use serde_json::{Value, json};
use testresult::TestResult;

use crate::{
    interface::server::tests::{HttpResponse, bearer, credentials, fixture, router, send},
    service::mutation::{RATING_TAG_OBSERVER, SHELF_OBSERVER},
};

const RATING: &str = "/api/v1/libraries/photos/entries/rating";
const TAGS: &str = "/api/v1/libraries/photos/entries/tags";
const FOLDER_SETTINGS: &str = "/api/v1/libraries/photos/entries/folder-settings";
const ALL_FOLDER_SETTINGS: &str = "/api/v1/folder-settings";
const VICTIM: &str = "/photos/victim.png";

#[cfg(test)]
fn spawn_request(router: axum::Router, token: String, method: Method, uri: String, body: Option<Value>) -> tokio::task::JoinHandle<TestResult<HttpResponse>> {
    tokio::spawn(async move { send(&router, method, &uri, &[("authorization", token.as_str())], body).await })
}

#[cfg(test)]
async fn joined(handle: tokio::task::JoinHandle<TestResult<HttpResponse>>) -> TestResult<HttpResponse> {
    let response = tokio::time::timeout(Duration::from_secs(10), handle).await???;
    Ok(response)
}

#[tokio::test]
async fn mutation_order_metadata_written_after_a_paused_delete_survives_and_reads_answer_test() -> TestResult {
    let fixture = fixture(ArchiveOptions::default()).await?;
    let state = fixture.server.state.clone();
    let router = router(&fixture);
    let setup = send(&router, Method::POST, "/api/v1/setup", &[], credentials("owner", "password1", "bearer")).await?;
    let token = bearer(&setup)?;
    let headers = &[("authorization", token.as_str())];
    let root = state.conf.libraries[0].path.clone();
    let victim = root.join("photos/victim.png");
    std::fs::write(&victim, b"old")?;

    // Create the default Shelf first, then give the victim metadata that the delete has to clear.
    assert_eq!(send(&router, Method::GET, "/api/v1/shelves", headers, None).await?.status, StatusCode::OK);
    for (uri, body) in [
        (format!("{RATING}?path={VICTIM}"), json!({"rating": "bad"})),
        (format!("{TAGS}?path={VICTIM}"), json!({"tags": ["old"]})),
        (format!("{FOLDER_SETTINGS}?path={VICTIM}"), json!({"display": {"wide": {"tileSize": 1}}})),
    ] {
        let saved = send(&router, Method::PUT, &uri, headers, Some(body)).await?;
        assert_eq!(saved.status, StatusCode::OK, "{uri}: {}", saved.body);
    }

    let baseline = state.changes.queued_command_count();
    let rating_stall = state.changes.stall_observer(RATING_TAG_OBSERVER);
    let shelf_stall = state.changes.stall_observer(SHELF_OBSERVER);
    let delete = spawn_request(
        router.clone(),
        token.clone(),
        Method::POST,
        "/api/v1/entries/delete".to_string(),
        Some(json!({"targets": [{"libraryId": "photos", "path": VICTIM, "view": "file"}]})),
    );
    tokio::time::timeout(Duration::from_secs(10), async {
        rating_stall.wait_reached().await;
        shelf_stall.wait_reached().await;
    })
    .await?;
    assert!(!victim.exists(), "the delete has changed the filesystem and its change waits in the paused observer queues");

    // The same path is created again before the delete's change has been applied.
    std::fs::write(&victim, b"new")?;
    let rating = spawn_request(
        router.clone(),
        token.clone(),
        Method::PUT,
        format!("{RATING}?path={VICTIM}"),
        Some(json!({"rating": "good"})),
    );
    let tags = spawn_request(router.clone(), token.clone(), Method::PUT, format!("{TAGS}?path={VICTIM}"), Some(json!({"tags": ["new"]})));
    let setting = spawn_request(
        router.clone(),
        token.clone(),
        Method::PUT,
        format!("{FOLDER_SETTINGS}?path={VICTIM}"),
        Some(json!({"display": {"wide": {"tileSize": 2}}})),
    );
    tokio::time::timeout(Duration::from_secs(10), state.changes.wait_for_queued_commands(baseline + 3)).await?;
    assert!(
        !rating.is_finished() && !tags.is_finished() && !setting.is_finished(),
        "the writes wait behind the delete's change in their observer queues"
    );

    // Reads do not wait on the paused queues.
    let listed = tokio::time::timeout(Duration::from_secs(10), async {
        send(&router, Method::GET, &format!("{RATING}?path={VICTIM}"), headers, None).await
    })
    .await??;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    assert_eq!(listed.body, json!({"rating": "bad"}), "the old rating remains until the delete's change is applied");
    let listed_tags = tokio::time::timeout(Duration::from_secs(10), async {
        send(&router, Method::GET, &format!("{TAGS}?path={VICTIM}"), headers, None).await
    })
    .await??;
    assert_eq!(listed_tags.status, StatusCode::OK, "{}", listed_tags.body);
    assert_eq!(listed_tags.body, json!({"tags": ["old"]}));
    let listed_settings = tokio::time::timeout(Duration::from_secs(10), async { send(&router, Method::GET, ALL_FOLDER_SETTINGS, headers, None).await }).await??;
    assert_eq!(listed_settings.status, StatusCode::OK, "{}", listed_settings.body);
    assert_eq!(listed_settings.body["settings"][0]["display"]["wide"]["tileSize"], 1);
    let listing = tokio::time::timeout(Duration::from_secs(10), async {
        send(
            &router,
            Method::POST,
            "/api/v1/entries",
            headers,
            Some(json!({
                "scope": {"locations": [{"libraryId": "photos", "path": "/"}], "recursive": false},
                "filter": {},
                "page": {"kind": "offset"}
            })),
        )
        .await
    })
    .await??;
    assert_eq!(listing.status, StatusCode::OK, "a listing answers while the queues are paused: {}", listing.body);

    rating_stall.release();
    shelf_stall.release();
    let deleted = joined(delete).await?;
    assert_eq!(deleted.status, StatusCode::ACCEPTED, "{}", deleted.body);
    assert_eq!(deleted.body["operation"]["status"], "succeeded");
    for saved in [joined(rating).await?, joined(tags).await?, joined(setting).await?] {
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    }

    let rating = send(&router, Method::GET, &format!("{RATING}?path={VICTIM}"), headers, None).await?;
    assert_eq!(rating.body, json!({"rating": "good"}), "the rating written after the delete survives its release");
    let tags = send(&router, Method::GET, &format!("{TAGS}?path={VICTIM}"), headers, None).await?;
    assert_eq!(tags.body, json!({"tags": ["new"]}), "the tags written after the delete survive its release");
    let settings = send(&router, Method::GET, ALL_FOLDER_SETTINGS, headers, None).await?;
    let settings = settings.body["settings"].as_array().ok_or("settings are missing")?;
    assert_eq!(settings.len(), 1, "the folder setting written after the delete survives its release: {}", settings[0]);
    assert_eq!(settings[0]["path"].as_str(), Some(VICTIM));
    assert_eq!(settings[0]["display"]["wide"]["tileSize"], 2);
    Ok(())
}

#[tokio::test]
async fn mutation_order_the_first_shelf_list_creates_the_default_shelf_through_the_shelf_queue_test() -> TestResult {
    let fixture = fixture(ArchiveOptions::default()).await?;
    let state = fixture.server.state.clone();
    let router = router(&fixture);
    let setup = send(&router, Method::POST, "/api/v1/setup", &[], credentials("owner", "password1", "bearer")).await?;
    let token = bearer(&setup)?;
    let headers = &[("authorization", token.as_str())];
    let baseline = state.changes.queued_command_count();
    let shelf_stall = state.changes.stall_observer(SHELF_OBSERVER);
    let listed = spawn_request(router.clone(), token.clone(), Method::GET, "/api/v1/shelves".to_string(), None);
    tokio::time::timeout(Duration::from_secs(10), state.changes.wait_for_queued_commands(baseline + 1)).await?;
    assert!(!listed.is_finished(), "the first list sends the default Shelf creation to the Shelf queue and waits for it");

    let settings = tokio::time::timeout(Duration::from_secs(10), async { send(&router, Method::GET, ALL_FOLDER_SETTINGS, headers, None).await }).await??;
    assert_eq!(settings.status, StatusCode::OK, "a read answers while the Shelf queue is paused");

    shelf_stall.release();
    let listed = joined(listed).await?;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    assert_eq!(listed.body["shelves"][0]["name"], "Timeline");
    assert_eq!(listed.body["defaultShelfId"], listed.body["shelves"][0]["id"]);
    Ok(())
}
