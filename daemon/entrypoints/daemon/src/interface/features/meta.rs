//! The daemon's liveness, the optional features it implements, and whether its owner is registered.
use async_trait::async_trait;
use axum_extra::extract::CookieJar;
use headers::Host;
use http::Method;

use omnius_pxna_interface::{apis, models};

use crate::{
    distribution::Distribution,
    interface::error::ApiError,
    interface::{ApiServer, session::Claims},
};

#[allow(unused_variables)]
#[async_trait]
impl apis::meta::Meta for ApiServer {
    type Claims = Claims;

    async fn get_capabilities(&self, method: &Method, host: &Host, cookies: &CookieJar, claims: &Self::Claims) -> std::result::Result<apis::meta::GetCapabilitiesResponse, ()> {
        Ok(apis::meta::GetCapabilitiesResponse::Status200_OptionalBrowsingFeaturesImplementedByThisDaemon(
            models::Capabilities::new(true, true, true, self.state.conf.logging.performance),
        ))
    }

    async fn get_health(&self, method: &Method, host: &Host, cookies: &CookieJar) -> std::result::Result<apis::meta::GetHealthResponse, ()> {
        Ok(apis::meta::GetHealthResponse::Status200_TheDaemonIsRunning(models::HealthResponse::new(true)))
    }

    async fn get_setup_status(&self, method: &Method, host: &Host, cookies: &CookieJar) -> std::result::Result<apis::meta::GetSetupStatusResponse, ()> {
        Ok(match self.state.auth.is_initialized().await {
            Ok(initialized) => apis::meta::GetSetupStatusResponse::Status200_CurrentSetupStatus(models::SetupStatus::new(initialized)),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn get_version(&self, method: &Method, host: &Host, cookies: &CookieJar, claims: &Self::Claims) -> std::result::Result<apis::meta::GetVersionResponse, ()> {
        let status = self.state.update.status();
        let mut info = models::VersionInfo::new(status.version, status.distribution.into(), status.check_enabled);
        info.latest = status.latest.map(|latest| models::LatestRelease {
            version: latest.version,
            url: latest.url,
            published_at: latest.published_at,
        });
        Ok(apis::meta::GetVersionResponse::Status200_TheDaemon(info))
    }
}

impl From<ApiError> for apis::meta::GetSetupStatusResponse {
    fn from(error: ApiError) -> Self {
        Self::Status500_InternalServerError(error.body)
    }
}

#[cfg(test)]
mod tests {
    use http::StatusCode;
    use omnius_pxna_engine::service::ArchiveOptions;
    use testresult::TestResult;

    use super::*;
    use crate::interface::server::tests::*;

    #[test]
    fn generated_input_validator_accepts_valid_and_rejects_empty_credentials_test() {
        use validator::Validate;

        let valid: models::InitialSetupRequest = serde_json::from_value(serde_json::json!({
            "username": "alice", "password": "password1", "sessionTransport": "cookie"
        }))
        .unwrap();
        assert!(valid.validate().is_ok());
        let invalid: models::InitialSetupRequest = serde_json::from_value(serde_json::json!({
            "username": "", "password": "", "sessionTransport": "cookie"
        }))
        .unwrap();
        let errors = invalid.validate().unwrap_err();
        assert!(errors.field_errors().contains_key("username"));
        assert!(errors.field_errors().contains_key("password"));
    }

    #[tokio::test]
    async fn setup_registers_one_owner_test() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        let router = router(&fixture);

        let status = send(&router, Method::GET, "/api/v1/setup/status", &[], None).await?;
        assert_eq!((status.status, status.body["initialized"].as_bool()), (StatusCode::OK, Some(false)));

        let (a, b) = tokio::join!(
            send(&router, Method::POST, "/api/v1/setup", &[], credentials("alice", "password1", "cookie")),
            send(&router, Method::POST, "/api/v1/setup", &[], credentials("bob", "password2", "cookie")),
        );
        let mut responses = [a?, b?];
        responses.sort_by_key(|response| response.status);
        assert_eq!(responses.iter().map(|response| response.status.as_u16()).collect::<Vec<_>>(), [201, 409]);
        let [created, conflict] = &responses;
        assert!(created.set_cookie().is_some_and(|value| value.starts_with("__Host-pxna_session=")));
        assert!(created.body.get("accessToken").is_none(), "cookie のセッションは token を本文に載せない");
        assert_eq!(conflict.body["code"], "AlreadyInitialized");

        let status = send(&router, Method::GET, "/api/v1/setup/status", &[], None).await?;
        assert_eq!(status.body["initialized"].as_bool(), Some(true));
        Ok(())
    }

    #[tokio::test]
    async fn version_requires_a_session_test() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        let router = router(&fixture);

        let response = send(&router, Method::GET, "/api/v1/version", &[], None).await?;
        assert_eq!(response.status, StatusCode::UNAUTHORIZED);
        Ok(())
    }

    #[tokio::test]
    async fn version_reports_the_check_result_test() -> TestResult {
        use crate::{
            distribution::Distribution,
            usecase::update::{UpdateService, fake_api::FakeApi},
        };

        let api = FakeApi::start(StatusCode::OK, crate::usecase::update::fake_api::release("v0.2.0")).await?;
        let mut fixture = fixture(ArchiveOptions::default()).await?;
        set_update(&mut fixture, UpdateService::new(true, Distribution::Windows, "v0.1.0", &api.base));
        check_for_updates(&fixture).await?;
        let router = router(&fixture);

        let created = send(&router, Method::POST, "/api/v1/setup", &[], credentials("alice", "password1", "cookie")).await?;
        assert_eq!(created.status, StatusCode::CREATED);
        let session_cookie = cookie(&created)?;

        let response = send(&router, Method::GET, "/api/v1/version", &[("cookie", &session_cookie)], None).await?;
        assert_eq!(response.status, StatusCode::OK);
        assert_eq!(response.body["version"], "v0.1.0");
        assert_eq!(response.body["distribution"], "windows");
        assert_eq!(response.body["checkEnabled"], true);
        assert_eq!(response.body["latest"]["version"], "0.2.0");
        assert_eq!(response.body["latest"]["url"], "https://github.com/omnius-labs/pxna/releases/tag/v0.2.0");
        assert!(response.body["latest"]["publishedAt"].is_string());
        api.stop();
        Ok(())
    }

    #[tokio::test]
    async fn version_reports_no_newer_release_and_a_turned_off_check_test() -> TestResult {
        use crate::{
            distribution::Distribution,
            usecase::update::{UpdateService, fake_api::FakeApi},
        };

        let api = FakeApi::start(StatusCode::OK, crate::usecase::update::fake_api::release("v0.2.0")).await?;
        let mut fixture = fixture(ArchiveOptions::default()).await?;
        set_update(&mut fixture, UpdateService::new(true, Distribution::Docker, "v0.3.0", &api.base));
        check_for_updates(&fixture).await?;
        let on_router = router(&fixture);
        let created = send(&on_router, Method::POST, "/api/v1/setup", &[], credentials("alice", "password1", "cookie")).await?;
        let session_cookie = cookie(&created)?;
        let response = send(&on_router, Method::GET, "/api/v1/version", &[("cookie", &session_cookie)], None).await?;
        assert_eq!(response.status, StatusCode::OK);
        assert_eq!(response.body["distribution"], "docker");
        assert!(response.body.get("latest").is_none());

        let mut off_fixture = crate::interface::server::tests::fixture(ArchiveOptions::default()).await?;
        set_update(&mut off_fixture, UpdateService::new(false, Distribution::Source, "v0.1.0", &api.base));
        let off_router = router(&off_fixture);
        let created = send(&off_router, Method::POST, "/api/v1/setup", &[], credentials("alice", "password1", "cookie")).await?;
        let session_cookie = cookie(&created)?;
        let response = send(&off_router, Method::GET, "/api/v1/version", &[("cookie", &session_cookie)], None).await?;
        assert_eq!(response.status, StatusCode::OK);
        assert_eq!(response.body["checkEnabled"], false);
        assert!(response.body.get("latest").is_none());
        api.stop();
        Ok(())
    }
}

impl From<Distribution> for models::Distribution {
    fn from(value: Distribution) -> Self {
        match value {
            Distribution::Docker => Self::Docker,
            Distribution::Windows => Self::Windows,
            Distribution::Source => Self::Source,
        }
    }
}
