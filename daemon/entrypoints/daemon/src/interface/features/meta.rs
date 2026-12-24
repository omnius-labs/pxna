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

    #[tokio::test]
    async fn a_setup_with_empty_credentials_is_refused() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        let router = router(&fixture);
        for (username, password) in [("", "password1"), ("alice", "")] {
            let response = send(&router, Method::POST, "/api/v1/setup", &[], credentials(username, password, "cookie")).await?;
            assert_eq!(response.status, StatusCode::BAD_REQUEST, "{username:?} {password:?}");
        }
        let status = send(&router, Method::GET, "/api/v1/setup/status", &[], None).await?;
        assert_eq!(status.body["initialized"].as_bool(), Some(false));
        Ok(())
    }

    // Concurrency: two first users must not both become the owner.
    #[tokio::test]
    async fn concurrent_setups_register_one_owner() -> TestResult {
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
        assert!(created.body.get("accessToken").is_none(), "a cookie session has no token in the body");
        assert_eq!(conflict.body["code"], "AlreadyInitialized");

        let status = send(&router, Method::GET, "/api/v1/setup/status", &[], None).await?;
        assert_eq!(status.body["initialized"].as_bool(), Some(true));
        Ok(())
    }

    #[tokio::test]
    async fn the_version_requires_a_session() -> TestResult {
        let fixture = fixture(ArchiveOptions::default()).await?;
        let router = router(&fixture);

        let response = send(&router, Method::GET, "/api/v1/version", &[], None).await?;
        assert_eq!(response.status, StatusCode::UNAUTHORIZED);
        Ok(())
    }

    #[tokio::test]
    async fn the_version_reports_the_newer_release_of_the_last_check() -> TestResult {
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
    async fn the_version_leaves_out_the_latest_release_when_there_is_none() -> TestResult {
        use crate::{
            distribution::Distribution,
            usecase::update::{UpdateService, fake_api::FakeApi},
        };

        let api = FakeApi::start(StatusCode::OK, crate::usecase::update::fake_api::release("v0.2.0")).await?;
        for (distribution, version, enabled, name) in [(Distribution::Docker, "v0.3.0", true, "docker"), (Distribution::Source, "v0.1.0", false, "source")] {
            let mut fixture = fixture(ArchiveOptions::default()).await?;
            set_update(&mut fixture, UpdateService::new(enabled, distribution, version, &api.base));
            if enabled {
                check_for_updates(&fixture).await?;
            }
            let router = router(&fixture);
            let created = send(&router, Method::POST, "/api/v1/setup", &[], credentials("alice", "password1", "cookie")).await?;
            let session_cookie = cookie(&created)?;
            let response = send(&router, Method::GET, "/api/v1/version", &[("cookie", &session_cookie)], None).await?;
            assert_eq!(response.status, StatusCode::OK, "{name}");
            assert_eq!(response.body["distribution"], name);
            assert_eq!(response.body["checkEnabled"], enabled, "{name}");
            assert!(response.body.get("latest").is_none(), "{name}");
        }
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
