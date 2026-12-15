//! That metadata writes wait behind earlier Library changes in their observer's queue (Library Mutation Design §5).

use std::{sync::Arc, time::Duration};

use http::{Method, StatusCode};
use omnius_pxna_engine::service::ArchiveOptions;
use serde_json::{Value, json};
use testresult::TestResult;
use tokio::{
    sync::{Semaphore, oneshot},
    task::JoinHandle,
};

use crate::{
    interface::server::tests::{HttpResponse, bearer, credentials, fixture, router, send},
    service::mutation::{LibraryChangeDispatcher, RATING_TAG_OBSERVER, SHELF_OBSERVER},
};

const RATING: &str = "/api/v1/libraries/photos/entries/rating";
const TAGS: &str = "/api/v1/libraries/photos/entries/tags";
const FOLDER_SETTINGS: &str = "/api/v1/libraries/photos/entries/folder-settings";
const ALL_FOLDER_SETTINGS: &str = "/api/v1/folder-settings";
const VICTIM: &str = "/photos/victim.png";

/// Keeps one observer's worker busy with a command, so that everything sent to its queue afterwards waits behind it.
struct Blocker {
    gate: Arc<Semaphore>,
    task: JoinHandle<crate::prelude::Result<()>>,
}

impl Blocker {
    async fn start(changes: &Arc<LibraryChangeDispatcher>, observer: &'static str) -> TestResult<Self> {
        let gate = Arc::new(Semaphore::new(0));
        let (started, running) = oneshot::channel();
        let task = {
            let (changes, gate) = (changes.clone(), gate.clone());
            tokio::spawn(async move {
                changes
                    .command(observer, async move {
                        started.send(()).ok();
                        gate.acquire().await.expect("the gate stays open").forget();
                        Ok(())
                    })
                    .await
            })
        };
        tokio::time::timeout(Duration::from_secs(10), running).await??;
        Ok(Self { gate, task })
    }

    async fn release(self) -> TestResult {
        self.gate.add_permits(1);
        tokio::time::timeout(Duration::from_secs(10), self.task).await???;
        Ok(())
    }
}

/// A signed-in client of the router.
struct Session {
    router: axum::Router,
    token: String,
}

impl Session {
    async fn start(router: axum::Router) -> TestResult<Self> {
        let setup = send(&router, Method::POST, "/api/v1/setup", &[], credentials("owner", "password1", "bearer")).await?;
        Ok(Self { token: bearer(&setup)?, router })
    }

    /// A request that has to answer within the time limit, as a read does while a queue is blocked.
    async fn request(&self, method: Method, uri: &str, body: Option<Value>) -> TestResult<HttpResponse> {
        let headers = [("authorization", self.token.as_str())];
        Ok(tokio::time::timeout(Duration::from_secs(10), send(&self.router, method, uri, &headers, body)).await??)
    }

    async fn get(&self, uri: &str) -> TestResult<Value> {
        let response = self.request(Method::GET, uri, None).await?;
        assert_eq!(response.status, StatusCode::OK, "{uri}: {}", response.body);
        Ok(response.body)
    }

    async fn put(&self, uri: &str, body: Value) -> TestResult {
        let response = self.request(Method::PUT, uri, Some(body)).await?;
        assert_eq!(response.status, StatusCode::OK, "{uri}: {}", response.body);
        Ok(())
    }

    /// Waits until `observer`'s queue has `count` more slots taken than `baseline`. A command takes its slot and sends in one step.
    async fn queued_after(changes: &LibraryChangeDispatcher, observer: &'static str, baseline: usize, count: usize) -> TestResult {
        tokio::time::timeout(Duration::from_secs(10), async {
            while changes.taken_slots(observer) < baseline + count {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await?;
        Ok(())
    }

    /// Sends a request from a task of its own, so that a test can look at it while it waits.
    fn pending(&self, method: Method, uri: String, body: Option<Value>) -> Pending {
        let (router, token) = (self.router.clone(), self.token.clone());
        Pending(tokio::spawn(async move { send(&router, method, &uri, &[("authorization", token.as_str())], body).await }))
    }
}

struct Pending(JoinHandle<TestResult<HttpResponse>>);

impl Pending {
    fn is_finished(&self) -> bool {
        self.0.is_finished()
    }

    async fn response(self) -> TestResult<HttpResponse> {
        Ok(tokio::time::timeout(Duration::from_secs(10), self.0).await???)
    }
}

#[tokio::test]
async fn mutation_order_metadata_written_after_a_blocked_delete_survives_and_reads_answer_test() -> TestResult {
    let fixture = fixture(ArchiveOptions::default()).await?;
    let state = fixture.server.state.clone();
    let session = Session::start(router(&fixture)).await?;
    let victim = state.conf.libraries[0].path.join("photos/victim.png");
    std::fs::write(&victim, b"old")?;

    // The default Shelf exists first, and the victim has metadata that the delete has to clear.
    session.get("/api/v1/shelves").await?;
    session.put(&format!("{RATING}?path={VICTIM}"), json!({"rating": "bad"})).await?;
    session.put(&format!("{TAGS}?path={VICTIM}"), json!({"tags": ["old"]})).await?;
    session
        .put(&format!("{FOLDER_SETTINGS}?path={VICTIM}"), json!({"display": {"wide": {"tileSize": 1}}}))
        .await?;

    let rating_block = Blocker::start(&state.changes, RATING_TAG_OBSERVER).await?;
    let shelf_block = Blocker::start(&state.changes, SHELF_OBSERVER).await?;
    let delete = session.pending(
        Method::POST,
        "/api/v1/entries/delete".to_string(),
        Some(json!({"targets": [{"libraryId": "photos", "path": VICTIM, "view": "file"}]})),
    );
    while victim.exists() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // The delete's change is sent before its commit releases the lock, so it waits behind the blockers once the lock is free.
    tokio::time::timeout(Duration::from_secs(10), state.mutation.wait_for_commits()).await?;
    let (rating_baseline, shelf_baseline) = (state.changes.taken_slots(RATING_TAG_OBSERVER), state.changes.taken_slots(SHELF_OBSERVER));

    // The same path is created again before the delete's change has been applied.
    std::fs::write(&victim, b"new")?;
    let rating = session.pending(Method::PUT, format!("{RATING}?path={VICTIM}"), Some(json!({"rating": "good"})));
    let tags = session.pending(Method::PUT, format!("{TAGS}?path={VICTIM}"), Some(json!({"tags": ["new"]})));
    let setting = session.pending(Method::PUT, format!("{FOLDER_SETTINGS}?path={VICTIM}"), Some(json!({"display": {"wide": {"tileSize": 2}}})));
    Session::queued_after(&state.changes, RATING_TAG_OBSERVER, rating_baseline, 2).await?;
    Session::queued_after(&state.changes, SHELF_OBSERVER, shelf_baseline, 1).await?;
    assert!(
        !rating.is_finished() && !tags.is_finished() && !setting.is_finished(),
        "the writes wait behind the delete's change in their observer queues"
    );

    // Reads, a Shelf list and a listing answer from their databases and snapshots while the queues are blocked.
    assert_eq!(
        session.get(&format!("{RATING}?path={VICTIM}")).await?,
        json!({"rating": "bad"}),
        "the old rating remains until the delete is applied"
    );
    assert_eq!(session.get(&format!("{TAGS}?path={VICTIM}")).await?, json!({"tags": ["old"]}));
    assert_eq!(session.get(ALL_FOLDER_SETTINGS).await?["settings"][0]["display"]["wide"]["tileSize"], 1);
    assert_eq!(
        session.get("/api/v1/shelves").await?["shelves"][0]["name"],
        "Timeline",
        "a list does not wait once the default Shelf exists"
    );
    let listing = json!({"scope": {"locations": [{"libraryId": "photos", "path": "/"}], "recursive": false}, "filter": {}, "page": {"kind": "offset"}});
    let listed = session.request(Method::POST, "/api/v1/entries", Some(listing)).await?;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);

    rating_block.release().await?;
    shelf_block.release().await?;
    let deleted = delete.response().await?;
    assert_eq!(deleted.status, StatusCode::ACCEPTED, "{}", deleted.body);
    assert_eq!(deleted.body["operation"]["status"], "succeeded");
    for saved in [rating.response().await?, tags.response().await?, setting.response().await?] {
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    }

    assert_eq!(
        session.get(&format!("{RATING}?path={VICTIM}")).await?,
        json!({"rating": "good"}),
        "the rating written after the delete survives it"
    );
    assert_eq!(
        session.get(&format!("{TAGS}?path={VICTIM}")).await?,
        json!({"tags": ["new"]}),
        "the tags written after the delete survive it"
    );
    let settings = session.get(ALL_FOLDER_SETTINGS).await?;
    let settings = settings["settings"].as_array().ok_or("settings are missing")?;
    assert_eq!(settings.len(), 1, "the folder setting written after the delete survives it: {settings:?}");
    assert_eq!(settings[0]["path"].as_str(), Some(VICTIM));
    assert_eq!(settings[0]["display"]["wide"]["tileSize"], 2);
    Ok(())
}

#[tokio::test]
async fn mutation_order_the_first_shelf_list_creates_the_default_shelf_through_the_shelf_queue_test() -> TestResult {
    let fixture = fixture(ArchiveOptions::default()).await?;
    let state = fixture.server.state.clone();
    let session = Session::start(router(&fixture)).await?;
    let block = Blocker::start(&state.changes, SHELF_OBSERVER).await?;
    let baseline = state.changes.taken_slots(SHELF_OBSERVER);

    let listed = session.pending(Method::GET, "/api/v1/shelves".to_string(), None);
    Session::queued_after(&state.changes, SHELF_OBSERVER, baseline, 1).await?;
    assert!(!listed.is_finished(), "the first list sends the default Shelf creation to the Shelf queue and waits for it");
    session.get(ALL_FOLDER_SETTINGS).await?;

    block.release().await?;
    let listed = listed.response().await?;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    assert_eq!(listed.body["shelves"][0]["name"], "Timeline");
    assert_eq!(listed.body["defaultShelfId"], listed.body["shelves"][0]["id"]);
    Ok(())
}
