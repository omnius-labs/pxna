//! The update check: asks GitHub for the latest release and holds the result for `GET /version` (design.md §9.5).

use std::{cmp::Ordering, sync::Arc, time::Duration};

use jiff::Timestamp;
use serde::Deserialize;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::{config::DaemonConfig, distribution::Distribution, prelude::*};

/// The daemon's own version, which `build.rs` records from `PXNA_BUILD_VERSION` or `git describe`.
pub const DAEMON_VERSION: &str = env!("GIT_TAG");

/// The API the daemon asks. The path below with it is the latest release, which leaves out prereleases and drafts.
const GITHUB_API_BASE: &str = "https://api.github.com";
const LATEST_RELEASE_PATH: &str = "/repos/omnius-labs/pxna/releases/latest";

/// The check starts this long after the daemon, so that it does not delay the first request of an owner.
const STARTUP_DELAY: Duration = Duration::from_secs(60);

/// The interval between checks.
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// The user agent of the request. It carries no version, and no other header identifies the daemon or its files.
const USER_AGENT: &str = "pxna";

/// The `[update]` section of the configuration.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UpdateConfig {
    /// Whether the daemon asks for the latest release. An owner who does not want the request turns it off.
    pub check: bool,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self { check: true }
    }
}

/// A release newer than this build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatestRelease {
    /// The release's version without the leading `v`, such as `0.2.0`.
    pub version: String,
    /// The release's page.
    pub url: String,
    pub published_at: Option<Timestamp>,
}

/// What `GET /version` returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateStatus {
    pub version: String,
    pub distribution: Distribution,
    pub check_enabled: bool,
    pub latest: Option<LatestRelease>,
}

/// When the check runs. The tests shorten it so that they do not wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateSchedule {
    pub startup_delay: Duration,
    pub interval: Duration,
}

impl Default for UpdateSchedule {
    fn default() -> Self {
        Self {
            startup_delay: STARTUP_DELAY,
            interval: CHECK_INTERVAL,
        }
    }
}

/// Asks for the latest release, and keeps the last successful answer in memory.
pub struct UpdateService {
    check: bool,
    distribution: Distribution,
    version: String,
    api_base: String,
    schedule: UpdateSchedule,
    client: reqwest::Client,
    latest: Mutex<Option<LatestRelease>>,
}

impl UpdateService {
    pub fn new(check: bool, distribution: Distribution, version: impl Into<String>, api_base: impl Into<String>) -> Self {
        Self {
            check,
            distribution,
            version: version.into(),
            api_base: api_base.into(),
            schedule: UpdateSchedule::default(),
            client: reqwest::Client::new(),
            latest: Mutex::new(None),
        }
    }

    /// The service of a daemon that takes its settings, its distribution, and its version from its build.
    pub fn for_config(conf: &DaemonConfig) -> Self {
        Self::new(conf.update.check, conf.distribution, DAEMON_VERSION, GITHUB_API_BASE)
    }

    // omnius-lint:debt(test-hook) remove together with the cleanup of the tests in this file
    #[cfg(test)]
    pub fn with_schedule(mut self, schedule: UpdateSchedule) -> Self {
        self.schedule = schedule;
        self
    }

    /// The state that `GET /version` reports now.
    pub fn status(&self) -> UpdateStatus {
        UpdateStatus {
            version: self.version.clone(),
            distribution: self.distribution,
            check_enabled: self.check,
            latest: self.latest.lock().clone(),
        }
    }

    /// Starts the background check, or returns `None` when `[update] check` turns it off.
    pub fn start(self: &Arc<Self>, token: CancellationToken) -> Option<JoinHandle<()>> {
        if !self.check {
            return None;
        }

        let service = self.clone();
        Some(tokio::spawn(async move {
            tokio::select! {
                _ = tokio::time::sleep(service.schedule.startup_delay) => {}
                _ = token.cancelled() => return,
            }

            loop {
                if let Err(error) = service.check().await {
                    warn!(error = ?error, "the update check failed");
                }
                tokio::select! {
                    _ = tokio::time::sleep(service.schedule.interval) => {}
                    _ = token.cancelled() => return,
                }
            }
        }))
    }

    /// Asks for the latest release once, and keeps the result when the release is newer than this build.
    /// A failure keeps the result of the last successful check.
    pub async fn check(&self) -> Result<()> {
        let response = self
            .client
            .get(format!("{}{LATEST_RELEASE_PATH}", self.api_base))
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(Error::new(ErrorKind::UnexpectedError).with_message(format!("the release API answered with status {}", response.status())));
        }

        let release: LatestReleaseResponse = response.json().await?;
        if let Some(latest) = release.newer_than(&self.version) {
            *self.latest.lock() = Some(latest);
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct LatestReleaseResponse {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    published_at: Option<Timestamp>,
}

impl LatestReleaseResponse {
    /// The release as a newer one, or `None` when its version is not newer than the daemon's.
    fn newer_than(&self, daemon_version: &str) -> Option<LatestRelease> {
        let release = SemanticVersion::parse(&self.tag_name)?;
        let daemon = SemanticVersion::parse(daemon_version)?;
        if release <= daemon {
            return None;
        }

        Some(LatestRelease {
            version: self.tag_name.strip_prefix('v').unwrap_or(&self.tag_name).to_string(),
            url: self.html_url.clone(),
            published_at: self.published_at,
        })
    }
}

/// A semantic version, as a release tag or a build records one. The suffix of `git describe` is not part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SemanticVersion {
    major: u64,
    minor: u64,
    patch: u64,
    /// The part after the hyphen, which a release tag has only when it is a prerelease.
    prerelease: Option<String>,
}

impl SemanticVersion {
    /// Reads `v0.1.0`, `0.1.0`, or `v0.1.0-3-gabc1234`, or returns `None` for anything else, such as `dev-run-5`.
    fn parse(value: &str) -> Option<Self> {
        let value = Self::without_git_describe(value.strip_prefix('v').unwrap_or(value));
        let (core, prerelease) = match value.split_once('-') {
            Some((core, prerelease)) => (core, Some(prerelease.to_string())),
            None => (value, None),
        };

        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }

        Some(Self { major, minor, patch, prerelease })
    }

    /// Drops the `-<n>-g<hash>` that `git describe` adds, so that a build from source counts as the release it follows.
    fn without_git_describe(value: &str) -> &str {
        let Some((head, hash)) = value.rsplit_once('-') else {
            return value;
        };
        if !hash.strip_prefix('g').is_some_and(|hash| !hash.is_empty() && hash.chars().all(|c| c.is_ascii_hexdigit())) {
            return value;
        }
        let Some((core, count)) = head.rsplit_once('-') else {
            return value;
        };
        if count.is_empty() || !count.chars().all(|c| c.is_ascii_digit()) {
            return value;
        }

        core
    }

    /// Orders prerelease identifiers as semver does: dot-separated parts, numeric ones by value, and the rest lexically.
    fn compare_prerelease(left: &str, right: &str) -> Ordering {
        let mut left = left.split('.');
        let mut right = right.split('.');
        loop {
            match (left.next(), right.next()) {
                (None, None) => return Ordering::Equal,
                (None, Some(_)) => return Ordering::Less,
                (Some(_), None) => return Ordering::Greater,
                (Some(left), Some(right)) => {
                    let ordering = match (left.parse::<u64>(), right.parse::<u64>()) {
                        (Ok(left), Ok(right)) => left.cmp(&right),
                        (Ok(_), Err(_)) => Ordering::Less,
                        (Err(_), Ok(_)) => Ordering::Greater,
                        (Err(_), Err(_)) => left.cmp(right),
                    };
                    if ordering != Ordering::Equal {
                        return ordering;
                    }
                }
            }
        }
    }
}

impl Ord for SemanticVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.prerelease, &other.prerelease) {
                // A release is newer than any prerelease of the same version.
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(left), Some(right)) => Self::compare_prerelease(left, right),
            })
    }
}

impl PartialOrd for SemanticVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
pub(crate) mod fake_api {
    use std::net::SocketAddr;

    use axum::{
        Json, Router,
        http::{HeaderMap, StatusCode},
        routing::get,
    };
    use serde_json::json;
    use testresult::TestResult;

    use super::*;

    /// A release API that answers with `body`, records the headers of every request, and can be stopped.
    pub(crate) struct FakeApi {
        pub(crate) base: String,
        pub(crate) requests: Arc<Mutex<Vec<HeaderMap>>>,
        handle: JoinHandle<()>,
    }

    impl FakeApi {
        pub(crate) async fn start(status: StatusCode, body: serde_json::Value) -> TestResult<Self> {
            let requests = Arc::new(Mutex::new(Vec::new()));
            let state = (requests.clone(), status, Arc::new(body));
            let router = Router::new()
                .route(
                    LATEST_RELEASE_PATH,
                    get(
                        |axum::extract::State((requests, status, body)): axum::extract::State<(Arc<Mutex<Vec<HeaderMap>>>, StatusCode, Arc<serde_json::Value>)>,
                         headers: HeaderMap| async move {
                            requests.lock().push(headers);
                            (status, Json(body.as_ref().clone()))
                        },
                    ),
                )
                .with_state(state);

            let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await?;
            let addr = listener.local_addr()?;
            let handle = tokio::spawn(async move {
                _ = axum::serve(listener, router).await;
            });

            Ok(Self {
                base: format!("http://{addr}"),
                requests,
                handle,
            })
        }

        pub(crate) fn stop(&self) {
            self.handle.abort();
        }

        pub(crate) fn request_count(&self) -> usize {
            self.requests.lock().len()
        }
    }

    pub(crate) fn release(tag: &str) -> serde_json::Value {
        json!({
            "tag_name": tag,
            "html_url": format!("https://github.com/omnius-labs/pxna/releases/tag/{tag}"),
            "published_at": "2026-12-01T09:00:00Z",
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::http::StatusCode;
    use testresult::TestResult;

    use super::fake_api::{FakeApi, release};
    use super::*;

    fn schedule() -> UpdateSchedule {
        UpdateSchedule {
            startup_delay: Duration::from_millis(10),
            interval: Duration::from_millis(10),
        }
    }

    async fn service_with(api: &FakeApi, version: &str) -> UpdateService {
        UpdateService::new(true, Distribution::Docker, version, &api.base).with_schedule(schedule())
    }

    #[tokio::test]
    async fn reports_a_newer_release_for_older_versions_test() -> TestResult {
        let api = FakeApi::start(StatusCode::OK, release("v0.2.0")).await?;
        for version in ["v0.1.0", "v0.1.0-3-gabc1234", "0.1.0"] {
            let service = service_with(&api, version).await;
            service.check().await?;
            let status = service.status();
            assert_eq!(status.version, version);
            assert_eq!(status.distribution, Distribution::Docker);
            assert!(status.check_enabled);
            let latest = status.latest.expect("a newer release");
            assert_eq!(latest.version, "0.2.0");
            assert_eq!(latest.url, "https://github.com/omnius-labs/pxna/releases/tag/v0.2.0");
            assert!(latest.published_at.is_some());
        }
        api.stop();
        Ok(())
    }

    #[tokio::test]
    async fn reports_no_newer_release_for_the_same_or_a_later_version_test() -> TestResult {
        let api = FakeApi::start(StatusCode::OK, release("v0.2.0")).await?;
        for version in ["v0.2.0", "v0.3.0", "dev-run-5"] {
            let service = service_with(&api, version).await;
            service.check().await?;
            assert_eq!(service.status().latest, None, "{version}");
        }

        // A build of a prerelease is told of the release that follows it.
        let service = service_with(&api, "v0.2.0-rc.1").await;
        service.check().await?;
        assert_eq!(service.status().latest.expect("the release of the prerelease").version, "0.2.0");
        api.stop();
        Ok(())
    }

    #[tokio::test]
    async fn turns_the_check_off_test() -> TestResult {
        let api = FakeApi::start(StatusCode::OK, release("v0.2.0")).await?;
        let service = Arc::new(UpdateService::new(false, Distribution::Docker, "v0.1.0", &api.base).with_schedule(schedule()));
        let token = CancellationToken::new();
        assert!(service.start(token.clone()).is_none());
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(api.request_count(), 0);
        let status = service.status();
        assert!(!status.check_enabled);
        assert_eq!(status.latest, None);
        token.cancel();
        api.stop();
        Ok(())
    }

    #[tokio::test]
    async fn keeps_the_last_result_when_a_check_fails_test() -> TestResult {
        let api = FakeApi::start(StatusCode::OK, release("v0.2.0")).await?;
        let service = service_with(&api, "v0.1.0").await;
        service.check().await?;
        assert!(service.status().latest.is_some());

        api.stop();
        assert!(service.check().await.is_err());
        assert_eq!(service.status().latest.expect("the result of the last successful check").version, "0.2.0");
        Ok(())
    }

    #[tokio::test]
    async fn sends_only_the_user_agent_and_no_identification_test() -> TestResult {
        let api = FakeApi::start(StatusCode::OK, release("v0.2.0")).await?;
        let service = service_with(&api, "v0.1.0").await;
        service.check().await?;

        let requests = api.requests.lock();
        let headers = requests.first().expect("one request");
        assert_eq!(headers.get(reqwest::header::USER_AGENT).and_then(|value| value.to_str().ok()), Some(USER_AGENT));
        for name in [
            reqwest::header::COOKIE,
            reqwest::header::AUTHORIZATION,
            reqwest::header::REFERER,
            reqwest::header::HeaderName::from_static("x-pxna-version"),
        ] {
            assert!(headers.get(&name).is_none(), "{name}");
        }
        api.stop();
        Ok(())
    }

    #[tokio::test]
    async fn checks_after_startup_and_again_after_the_interval_test() -> TestResult {
        let api = FakeApi::start(StatusCode::OK, release("v0.2.0")).await?;
        let service = Arc::new(service_with(&api, "v0.1.0").await);
        let token = CancellationToken::new();
        let handle = service.start(token.clone()).expect("the check is on");

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while api.request_count() < 2 {
            assert!(std::time::Instant::now() < deadline, "the check did not run twice");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        token.cancel();
        handle.await?;
        api.stop();
        Ok(())
    }

    #[test]
    fn reads_the_versions_of_releases_and_builds_test() {
        for (value, expected) in [
            ("v0.1.0", Some((0, 1, 0))),
            ("0.1.0", Some((0, 1, 0))),
            ("v0.1.0-3-gabc1234", Some((0, 1, 0))),
            ("v10.20.30", Some((10, 20, 30))),
            ("dev-run-5", None),
            ("v0.1", None),
            ("v0.1.0.1", None),
            ("v1.2.3-rc.1", Some((1, 2, 3))),
        ] {
            assert_eq!(
                SemanticVersion::parse(value).map(|version| (version.major, version.minor, version.patch)),
                expected,
                "{value}"
            );
        }
        assert_eq!(SemanticVersion::parse("v1.2.3-rc.1").map(|version| version.prerelease), Some(Some(String::from("rc.1"))));
    }

    #[test]
    fn orders_prereleases_as_semantic_versions_test() {
        let version = |value: &str| SemanticVersion::parse(value).expect(value);
        assert!(version("v0.2.0") > version("v0.1.0"));
        assert!(version("v0.2.0") > version("v0.2.0-rc.1"));
        assert!(version("v0.2.0-rc.2") < version("v0.2.0-rc.10"));
        assert!(version("v0.2.0-rc.10") > version("v0.2.0-rc.9"));
        assert!(version("v0.2.0-alpha") < version("v0.2.0-rc.1"));
    }
}
