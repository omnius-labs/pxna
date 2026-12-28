use axum::{extract::Request, middleware::Next, response::Response};
use http::{
    HeaderMap, Method,
    header::{COOKIE, HOST, ORIGIN},
};

use omnius_pxna_interface::models;

use crate::{
    interface::error::{ApiError, ApiStatus},
    interface::session::{INSECURE_SESSION_COOKIE_NAME, SESSION_COOKIE_NAME},
};

/// セッションの cookie を持つ変更系の要求で、`Origin` が `Host` と一致するかを検証する（design.md §8.5）。
pub struct OriginCheck;

impl OriginCheck {
    /// `axum::middleware::from_fn` に渡す middleware。検証に通らない要求は、生成されたルータへ渡さずに 403 を返す。
    pub async fn middleware(request: Request, next: Next) -> Response {
        if Self::is_allowed(request.method(), request.headers()) {
            next.run(request).await
        } else {
            ApiError::new(ApiStatus::Forbidden, models::ErrorKind::Forbidden, Some("origin does not match host".to_string())).into_response()
        }
    }

    /// cookie を持たない要求は、ブラウザが勝手に資格情報を付けて送ることがないため検証しない。
    fn is_allowed(method: &Method, headers: &HeaderMap) -> bool {
        if matches!(*method, Method::GET | Method::HEAD) || !Self::has_session_cookie(headers) {
            return true;
        }
        Self::matches_host(headers)
    }

    /// image socket の WebSocket の upgrade は `GET` なので `middleware` を素通りするが、ブラウザは cookie を付けて送る。
    /// そのため socket 自身が、cookie を持つ upgrade に同じ検証をする（design.md §8.5）。
    pub fn allows_upgrade(headers: &HeaderMap) -> bool {
        !Self::has_session_cookie(headers) || Self::matches_host(headers)
    }

    /// `Origin` がない要求を通すと、`Origin` を付けずに送らせる手段が見つかった時点で検証全体を迂回される。
    fn matches_host(headers: &HeaderMap) -> bool {
        let host = headers.get(HOST).and_then(|value| value.to_str().ok());
        let origin = headers.get(ORIGIN).and_then(|value| value.to_str().ok()).and_then(Self::authority);
        matches!((host, origin), (Some(host), Some(origin)) if host.eq_ignore_ascii_case(origin))
    }

    fn has_session_cookie(headers: &HeaderMap) -> bool {
        headers
            .get_all(COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(';'))
            .map(str::trim_start)
            .any(|pair| {
                [SESSION_COOKIE_NAME, INSECURE_SESSION_COOKIE_NAME]
                    .iter()
                    .any(|name| pair.strip_prefix(name).is_some_and(|rest| rest.starts_with('=')))
            })
    }

    /// `scheme://host[:port]` の `host[:port]` を返す。`null` のような scheme のない値は一致させない。
    fn authority(origin: &str) -> Option<&str> {
        let (_, authority) = origin.split_once("://")?;
        (!authority.is_empty() && !authority.contains('/')).then_some(authority)
    }
}

#[cfg(test)]
mod tests {
    use axum::{Router, body::Body, routing::any};
    use http::StatusCode;
    use testresult::TestResult;
    use tower::ServiceExt as _;

    use super::*;

    const SESSION_COOKIE: &str = "__Host-pxna_session=token";

    async fn status(method: Method, headers: &[(&str, &str)]) -> TestResult<StatusCode> {
        let router = Router::new()
            .route("/", any(|| async { StatusCode::OK }))
            .layer(axum::middleware::from_fn(OriginCheck::middleware));
        let mut request = http::Request::builder().method(method).uri("/").header(HOST, "localhost:6050");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        Ok(router.oneshot(request.body(Body::empty())?).await?.status())
    }

    #[tokio::test]
    async fn an_unsafe_request_with_a_session_cookie_from_another_origin_is_rejected() -> TestResult {
        for (method, headers, case) in [
            (Method::POST, &[("cookie", SESSION_COOKIE)][..], "no origin"),
            (Method::POST, &[("cookie", SESSION_COOKIE), ("origin", "http://evil.example")], "another host"),
            (Method::DELETE, &[("cookie", SESSION_COOKIE), ("origin", "null")], "a null origin"),
            (
                Method::POST,
                &[("cookie", "pxna_session=token"), ("origin", "http://evil.example")],
                "the insecure cookie name",
            ),
            (
                Method::PUT,
                &[("cookie", "theme=dark; __Host-pxna_session=token"), ("origin", "http://localhost")],
                "another port",
            ),
        ] {
            assert_eq!(status(method, headers).await?, StatusCode::FORBIDDEN, "{case}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn same_origin_safe_and_cookieless_requests_are_allowed() -> TestResult {
        for (method, headers, case) in [
            (Method::POST, &[("cookie", SESSION_COOKIE), ("origin", "http://localhost:6050")][..], "the same origin"),
            (Method::GET, &[("cookie", SESSION_COOKIE), ("origin", "http://evil.example")], "a safe method"),
            (Method::HEAD, &[("cookie", SESSION_COOKIE)], "a safe method without an origin"),
            (Method::POST, &[], "before setup and login"),
            (Method::POST, &[("authorization", "Bearer token"), ("origin", "http://evil.example")], "a bearer request"),
            (Method::POST, &[("cookie", "theme=dark")], "a cookie that is not of a session"),
        ] {
            assert_eq!(status(method, headers).await?, StatusCode::OK, "{case}");
        }
        Ok(())
    }
}
