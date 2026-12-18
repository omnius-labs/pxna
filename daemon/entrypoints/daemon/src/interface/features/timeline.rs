use async_trait::async_trait;
use axum_extra::extract::CookieJar;
use headers::Host;
use http::Method;

use omnius_pxna_interface::{apis, models};

use crate::{
    interface::error::{ApiError, ApiStatus},
    interface::{ApiServer, session::Claims, wire::Wire},
    prelude::*,
};
use omnius_pxna_engine::service::TimelineStatus;

#[allow(unused_variables)]
#[async_trait]
impl apis::timeline::Timeline for ApiServer {
    type Claims = Claims;

    async fn get_timeline_status(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        query_params: &models::GetTimelineStatusQueryParams,
    ) -> std::result::Result<apis::timeline::GetTimelineStatusResponse, ()> {
        let statuses = async {
            let library_ids = Self::library_ids(&query_params.library_ids);
            self.state.timeline.libraries(&library_ids)?;
            let mut statuses = Vec::new();
            for library_id in &library_ids {
                statuses.push(Self::status(self.state.timeline.status(library_id).await?));
            }
            Ok::<_, Error>(models::TimelineStatuses::new(statuses))
        }
        .await;
        Ok(match statuses {
            Ok(statuses) => apis::timeline::GetTimelineStatusResponse::Status200_StateOfTheScans(statuses),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn start_timeline_scans(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        body: &models::TimelineScanRequest,
    ) -> std::result::Result<apis::timeline::StartTimelineScansResponse, ()> {
        let operations = (|| {
            let library_ids = Self::library_ids(&body.library_ids);
            // 1 つでも知らない Library があれば、どの集計も始めない。
            self.state.timeline.libraries(&library_ids)?;
            let mut operations = Vec::new();
            for library_id in &library_ids {
                let scan = self.state.timeline.scan(library_id)?;
                operations.push(self.state.operations.follow_scan(library_id, scan));
            }
            Ok::<_, Error>(models::OperationList::new(operations.iter().map(Wire::wire).collect()))
        })();
        Ok(match operations {
            Ok(operations) => apis::timeline::StartTimelineScansResponse::Status202_OneOperationPerLibrary(operations),
            Err(error) => ApiError::from(error).into(),
        })
    }
}

impl ApiServer {
    fn library_ids(ids: &[models::LibraryId]) -> Vec<String> {
        ids.iter().map(|id| id.0.clone()).collect()
    }

    fn status(status: TimelineStatus) -> models::TimelineStatus {
        let mut model = models::TimelineStatus::new(status.library_id, status.running, status.processed_files);
        model.completed_at = status.completed_at;
        model
    }
}

impl From<ApiError> for apis::timeline::GetTimelineStatusResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::timeline::StartTimelineScansResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

#[cfg(test)]
mod tests {
    use http::StatusCode;
    use omnius_pxna_engine::service::ArchiveOptions;
    use serde_json::json;
    use testresult::TestResult;

    use super::*;
    use crate::interface::server::tests::*;
    use crate::usecase::operation::OperationStatus;

    #[tokio::test]
    async fn timeline_spans_the_given_libraries_test() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        let state = &fixture.server.state;
        std::fs::write(state.conf.libraries[0].path.join("photos/p.png"), b"p")?;
        std::fs::write(state.conf.libraries[1].path.join("v.png"), b"v")?;
        let router = router(&fixture);
        let setup = send(&router, Method::POST, "/api/v1/setup", &[], credentials("owner", "password1", "bearer")).await?;
        let bearer = bearer(&setup)?;
        let headers = &[("authorization", bearer.as_str())];

        let scans = send(&router, Method::POST, "/api/v1/timeline/scans", headers, Some(json!({"libraryIds": ["photos", "videos"]}))).await?;
        assert_eq!(scans.status, StatusCode::ACCEPTED, "{}", scans.body);
        let operations = scans.body["operations"].as_array().cloned().unwrap_or_default();
        assert_eq!(operations.len(), 2, "one Operation per Library");
        assert_eq!(operations[1]["libraryId"], "videos");
        for operation in &operations {
            assert_eq!(operation["kind"], "timelineScan");
            let id = operation["id"].as_str().ok_or("operation id")?;
            let finished = wait_operation(state, id).await?;
            assert_eq!(finished.status, OperationStatus::Succeeded, "{finished:?}");
            assert!(finished.processed_count >= 1, "the files the scan read: {finished:?}");
            let cancelled = send(&router, Method::POST, &format!("/api/v1/operations/{id}/cancel"), headers, None).await?;
            assert_eq!(cancelled.body["operation"]["status"], "succeeded");
        }
        let both = "libraryIds=photos&libraryIds=videos";
        let status = send(&router, Method::GET, &format!("/api/v1/timeline/status?{both}"), headers, None).await?;
        assert_eq!(status.status, StatusCode::OK);
        let libraries = status.body["libraries"].as_array().cloned().unwrap_or_default();
        assert!(
            libraries.len() == 2 && libraries.iter().all(|library| library["running"] == false && library["completedAt"].is_string()),
            "{}",
            status.body
        );

        // The timeline is read through `listEntries`: the roots of the Libraries, with the insides of archives, in timeline-date order.
        let timeline = |libraries: &[&str], page: serde_json::Value| {
            let locations = libraries.iter().map(|id| json!({"libraryId": id, "path": "/"})).collect::<Vec<_>>();
            json!({
                "scope": {"locations": locations, "recursive": true, "insideArchives": true},
                "filter": {"kinds": ["image", "video"]},
                "sort": "timeline_date",
                "page": page,
            })
        };
        let entries = send(
            &router,
            Method::POST,
            "/api/v1/entries",
            headers,
            Some(timeline(&["photos", "videos"], json!({"kind": "cursor"}))),
        )
        .await?;
        assert_eq!(entries.status, StatusCode::OK, "{}", entries.body);
        let listed = entries.body["items"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|entry| format!("{}{}", entry["libraryId"].as_str().unwrap_or_default(), entry["entry"]["path"].as_str().unwrap_or_default()))
            .collect::<Vec<_>>();
        assert!(listed.contains(&"photos/photos/p.png".to_string()), "{listed:?}");
        assert!(listed.contains(&"videos/v.png".to_string()), "{listed:?}");
        let only = send(&router, Method::POST, "/api/v1/entries", headers, Some(timeline(&["videos"], json!({"kind": "cursor"})))).await?;
        assert_eq!(only.body["items"].as_array().map(Vec::len), Some(1));

        let mut months_body = timeline(&["photos", "videos"], json!(null));
        months_body.as_object_mut().ok_or("object")?.retain(|key, _| key == "scope" || key == "filter");
        let months = send(&router, Method::POST, "/api/v1/entries/months", headers, Some(months_body)).await?;
        let total = months.body["months"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|month| month["count"].as_u64().unwrap_or(0))
            .sum::<u64>();
        assert_eq!(total, listed.len() as u64);

        let around = send(
            &router,
            Method::POST,
            "/api/v1/entries",
            headers,
            Some(timeline(
                &["photos", "videos"],
                json!({"kind": "cursor", "limit": 1, "around": {"libraryId": "videos", "path": "/v.png"}}),
            )),
        )
        .await?;
        assert_eq!(around.body["items"][0]["libraryId"], "videos");

        assert_eq!(
            send(&router, Method::GET, "/api/v1/timeline/status?libraryIds=nope", headers, None).await?.status,
            StatusCode::NOT_FOUND
        );
        for removed in ["/api/v1/timeline/entries?libraryIds=photos", "/api/v1/timeline/months?libraryIds=photos"] {
            assert_eq!(send(&router, Method::GET, removed, headers, None).await?.status, StatusCode::NOT_FOUND, "{removed}");
        }
        let removed = send(&router, Method::POST, "/api/v1/timeline/refresh", headers, Some(json!({"libraryIds": ["photos"]}))).await?;
        assert_eq!(removed.status, StatusCode::NOT_FOUND);
        let rejected = send(&router, Method::POST, "/api/v1/timeline/scans", headers, Some(json!({"libraryIds": ["photos", "nope"]}))).await?;
        assert_eq!(rejected.status, StatusCode::NOT_FOUND);
        Ok(())
    }

    #[tokio::test]
    async fn a_failed_scan_omits_database_diagnostics_from_the_operation_test() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        let state = &fixture.server.state;
        let router = router(&fixture);
        let setup = send(&router, Method::POST, "/api/v1/setup", &[], credentials("owner", "password1", "bearer")).await?;
        let token = bearer(&setup)?;
        let headers = &[("authorization", token.as_str())];

        let file = state.conf.core.state_dir.join("timeline/index.db");
        let db = sqlx::SqlitePool::connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(file)).await?;
        sqlx::query("CREATE TRIGGER fail_scan BEFORE INSERT ON timeline_scans BEGIN SELECT RAISE(ABORT, 'private-scan-diagnostic'); END")
            .execute(&db)
            .await?;

        let scans = send(&router, Method::POST, "/api/v1/timeline/scans", headers, Some(json!({"libraryIds": ["photos"]}))).await?;
        assert_eq!(scans.status, StatusCode::ACCEPTED);
        let id = scans.body["operations"][0]["id"].as_str().ok_or("operation id")?;
        assert_eq!(wait_operation(state, id).await?.status, OperationStatus::Failed);
        let response = send(&router, Method::GET, &format!("/api/v1/operations/{id}"), headers, None).await?;
        assert_eq!(response.status, StatusCode::OK);
        assert_eq!(response.body["operation"]["failedEntries"], json!([{"path": "/", "kind": "InternalServerError"}]));
        Ok(())
    }

    #[tokio::test]
    async fn a_scan_request_joins_the_running_scan_test() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        let state = &fixture.server.state;
        std::fs::write(state.conf.libraries[0].path.join("photos/p.png"), b"p")?;
        // Nothing awaits between the requests, so the first scan is still running when the second one is made.
        let first = state.operations.follow_scan("photos", state.timeline.scan("photos")?);
        let again = state.operations.follow_scan("photos", state.timeline.scan("photos")?);
        assert_eq!(first.id, again.id);
        assert_eq!(wait_operation(state, &first.id).await?.status, OperationStatus::Succeeded);
        let next = state.operations.follow_scan("photos", state.timeline.scan("photos")?);
        assert_ne!(next.id, first.id, "a finished scan is not joined");
        assert_eq!(wait_operation(state, &next.id).await?.status, OperationStatus::Succeeded);
        Ok(())
    }
}
