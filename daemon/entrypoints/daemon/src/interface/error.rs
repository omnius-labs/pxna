use omnius_pxna_interface::models;

use crate::{prelude::*, usecase::operation::FailureCause};

/// API 応答の HTTP ステータスの区分。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiStatus {
    BadRequest,
    Unauthorized,
    Forbidden,
    NotFound,
    Conflict,
    RangeNotSatisfiable,
    GatewayTimeout,
    InternalServerError,
    PayloadTooLarge,
    InsufficientStorage,
    Gone,
}

impl ApiStatus {
    pub fn status_code(self) -> http::StatusCode {
        match self {
            ApiStatus::BadRequest => http::StatusCode::BAD_REQUEST,
            ApiStatus::Unauthorized => http::StatusCode::UNAUTHORIZED,
            ApiStatus::Forbidden => http::StatusCode::FORBIDDEN,
            ApiStatus::NotFound => http::StatusCode::NOT_FOUND,
            ApiStatus::Conflict => http::StatusCode::CONFLICT,
            ApiStatus::RangeNotSatisfiable => http::StatusCode::RANGE_NOT_SATISFIABLE,
            ApiStatus::GatewayTimeout => http::StatusCode::GATEWAY_TIMEOUT,
            ApiStatus::InternalServerError => http::StatusCode::INTERNAL_SERVER_ERROR,
            ApiStatus::PayloadTooLarge => http::StatusCode::PAYLOAD_TOO_LARGE,
            ApiStatus::InsufficientStorage => http::StatusCode::INSUFFICIENT_STORAGE,
            ApiStatus::Gone => http::StatusCode::GONE,
        }
    }
}

/// 契約の `Problem` の media type。
pub const PROBLEM_CONTENT_TYPE: &str = "application/problem+json";

/// daemon の `Error` を、API の `ErrorKind` と HTTP ステータスへ写した値。
///
/// 内部の分類をそのまま外へ出さず、design.md §4.4 の対応表に沿って利用者可視の種別へまとめる。
#[derive(Debug, Clone, PartialEq)]
pub struct ApiError {
    pub status: ApiStatus,
    pub body: models::Problem,
}

impl ApiError {
    pub fn from_error(error: &Error) -> Self {
        let (status, code) = Self::classify(error);
        if status == ApiStatus::InternalServerError {
            let api = Self::new(status, code, None);
            // 内部の詳細は log にだけ残し、応答へは出さない。応答の `requestId` で log の行を引ける。
            tracing::error!(error = ?error, request_id = %api.body.request_id, "request failed");
            api
        } else {
            Self::new(status, code, error.public_message().map(str::to_string))
        }
    }

    /// The API code and the message of one failed Entry of an Operation. An internal failure shows no message, like a failed request.
    pub fn failure(cause: &FailureCause) -> (models::ErrorKind, Option<String>) {
        match cause {
            FailureCause::ScanFailed => (models::ErrorKind::InternalServerError, None),
            FailureCause::Error(error) => {
                let (status, code) = Self::classify(error);
                let detail = (status != ApiStatus::InternalServerError).then(|| error.public_message().map(str::to_string)).flatten();
                (code, detail)
            }
        }
    }

    /// The API code of an error, as it is reported for one Entry of a listing.
    pub fn code(error: &Error) -> models::ErrorKind {
        Self::classify(error).1
    }

    fn classify(error: &Error) -> (ApiStatus, models::ErrorKind) {
        use models::ErrorKind as ApiErrorKind;

        match error.kind() {
            ErrorKind::PayloadTooLarge => (ApiStatus::PayloadTooLarge, ApiErrorKind::PayloadTooLarge),
            ErrorKind::IoError if Self::disk_full(error) => (ApiStatus::InsufficientStorage, ApiErrorKind::InsufficientStorage),
            ErrorKind::InvalidInput => (ApiStatus::BadRequest, ApiErrorKind::InvalidRequest),
            // 壊れた archive は、開けない archive と同じく対象 file についての事実として返す。
            ErrorKind::UnsupportedType | ErrorKind::InvalidFormat => (ApiStatus::BadRequest, ApiErrorKind::UnsupportedType),
            ErrorKind::LimitExceeded => (ApiStatus::BadRequest, ApiErrorKind::LimitExceeded),
            ErrorKind::PasswordRequired => (ApiStatus::Forbidden, ApiErrorKind::PasswordRequired),
            ErrorKind::ReadOnly => (ApiStatus::Forbidden, ApiErrorKind::Forbidden),
            ErrorKind::Unauthenticated => (ApiStatus::Unauthorized, ApiErrorKind::Unauthorized),
            ErrorKind::NotFound => (ApiStatus::NotFound, ApiErrorKind::NotFound),
            // daemon が終わらせたものは Video セッションだけで、契約の種別も `SessionEvicted` だけである。
            ErrorKind::Gone => (ApiStatus::Gone, ApiErrorKind::SessionEvicted),
            ErrorKind::SourceChanged | ErrorKind::AlreadyExists => (ApiStatus::Conflict, ApiErrorKind::Conflict),
            ErrorKind::RangeNotSatisfiable => (ApiStatus::RangeNotSatisfiable, ApiErrorKind::RangeNotSatisfiable),
            // archive の展開か ffmpeg による生成が期限を過ぎた。Cancelled は応答を受け取る相手がいないので 500 のままにする。
            ErrorKind::Timeout => (ApiStatus::GatewayTimeout, ApiErrorKind::Timeout),
            _ => (ApiStatus::InternalServerError, ApiErrorKind::InternalServerError),
        }
    }

    pub fn new(status: ApiStatus, code: models::ErrorKind, detail: Option<String>) -> Self {
        Self {
            status,
            body: Self::problem(status.status_code(), code, detail),
        }
    }

    /// `status` の `Problem`。`requestId` は要求ごとに新しく振る。
    pub fn problem(status: http::StatusCode, code: models::ErrorKind, detail: Option<String>) -> models::Problem {
        let title = status.canonical_reason().unwrap_or("Error").to_string();
        let request_id = uuid::Uuid::new_v4().simple().to_string();
        let mut body = models::Problem::new("about:blank".to_string(), title, i32::from(status.as_u16()), code, request_id);
        body.detail = detail;
        body
    }

    fn disk_full(error: &Error) -> bool {
        let mut source = std::error::Error::source(error);
        while let Some(cause) = source {
            if let Some(io) = cause.downcast_ref::<std::io::Error>()
                && io.kind() == std::io::ErrorKind::StorageFull
            {
                return true;
            }
            source = cause.source();
        }
        false
    }

    pub fn status_code(&self) -> http::StatusCode {
        self.status.status_code()
    }

    /// 契約の `Problem` を本文に持つ応答にする。生成されたルータの外の route と middleware が使う。
    pub fn into_response(self) -> axum::response::Response {
        Self::problem_response(self.status_code(), &self.body)
    }

    pub fn problem_response(status: http::StatusCode, body: &models::Problem) -> axum::response::Response {
        use axum::response::IntoResponse as _;
        match serde_json::to_vec(body) {
            Ok(bytes) => (status, [(http::header::CONTENT_TYPE, PROBLEM_CONTENT_TYPE)], bytes).into_response(),
            Err(error) => {
                tracing::error!(?error, "failed to serialize a problem");
                status.into_response()
            }
        }
    }

    /// 認証が要る route で、セッションを取り出せなかったときの応答。
    pub fn unauthorized() -> Self {
        Self::new(ApiStatus::Unauthorized, models::ErrorKind::Unauthorized, Some("Authentication is required.".to_string()))
    }
}

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        Self::from_error(&error)
    }
}

#[cfg(test)]
mod tests {
    use models::ErrorKind as ApiErrorKind;

    use super::*;

    #[test]
    fn an_engine_error_maps_to_its_status_and_code() {
        let cases = [
            (omnius_pxna_engine::ErrorKind::UnsupportedType, ApiStatus::BadRequest, ApiErrorKind::UnsupportedType),
            (omnius_pxna_engine::ErrorKind::LimitExceeded, ApiStatus::BadRequest, ApiErrorKind::LimitExceeded),
            (omnius_pxna_engine::ErrorKind::PasswordRequired, ApiStatus::Forbidden, ApiErrorKind::PasswordRequired),
            (omnius_pxna_engine::ErrorKind::ReadOnly, ApiStatus::Forbidden, ApiErrorKind::Forbidden),
            (omnius_pxna_engine::ErrorKind::SourceChanged, ApiStatus::Conflict, ApiErrorKind::Conflict),
            (omnius_pxna_engine::ErrorKind::Unauthenticated, ApiStatus::Unauthorized, ApiErrorKind::Unauthorized),
            (omnius_pxna_engine::ErrorKind::Timeout, ApiStatus::GatewayTimeout, ApiErrorKind::Timeout),
            (omnius_pxna_engine::ErrorKind::Cancelled, ApiStatus::InternalServerError, ApiErrorKind::InternalServerError),
            (
                omnius_pxna_engine::ErrorKind::UnexpectedError,
                ApiStatus::InternalServerError,
                ApiErrorKind::InternalServerError,
            ),
        ];
        for (engine_kind, status, api_kind) in cases {
            let error: Error = omnius_pxna_engine::Error::new(engine_kind.clone()).with_message("detail").into();
            let api = ApiError::from(error);
            assert_eq!(api.status, status, "{engine_kind:?}");
            assert_eq!(api.body.code, api_kind, "{engine_kind:?}");
        }
    }

    #[tokio::test]
    async fn a_timeout_answers_a_gateway_timeout_problem() -> testresult::TestResult {
        let error: Error = omnius_pxna_engine::Error::new(omnius_pxna_engine::ErrorKind::Timeout)
            .with_message("extract timed out")
            .into();
        let response = ApiError::from(error).into_response();
        assert_eq!(response.status(), http::StatusCode::GATEWAY_TIMEOUT);

        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
        let body: serde_json::Value = serde_json::from_slice(&bytes)?;
        assert_eq!(body["code"], "Timeout");
        assert_eq!(body["status"], 504);
        assert_eq!(body["detail"], "extract timed out");
        Ok(())
    }

    #[test]
    fn an_internal_error_does_not_show_its_message() {
        let error: Error = omnius_pxna_engine::Error::new(omnius_pxna_engine::ErrorKind::IoError)
            .with_message("/host/secret/path")
            .into();
        let api = ApiError::from(error);
        assert_eq!(api.status, ApiStatus::InternalServerError);
        assert_eq!(api.body.detail, None);
    }
}
