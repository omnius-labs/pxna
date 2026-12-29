use async_trait::async_trait;
use axum::body::Bytes;
use axum_extra::extract::CookieJar;
use headers::Host;
use http::Method;

use omnius_pxna_interface::{apis, models};

use crate::{
    interface::error::{ApiError, ApiStatus},
    interface::{ApiServer, convert::FromWire, session::Claims, wire::Wire},
};

mod route;

pub use route::*;

#[allow(unused_variables)]
#[async_trait]
impl apis::uploads::Uploads for ApiServer {
    type Claims = Claims;

    async fn commit_upload(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::CommitUploadPathParams,
    ) -> std::result::Result<apis::uploads::CommitUploadResponse, ()> {
        Ok(match self.state.uploads.commit(&path_params.library_id, &path_params.upload_id).await {
            Ok(file) => apis::uploads::CommitUploadResponse::Status201_FileCreatedAtTheTargetPath(models::FileResponse::new(file.wire())),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn create_upload(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::CreateUploadPathParams,
        body: &models::UploadCreateRequest,
    ) -> std::result::Result<apis::uploads::CreateUploadResponse, ()> {
        Ok(match self.state.uploads.create(&path_params.library_id, &FromWire::upload(body)).await {
            Ok(file) => apis::uploads::CreateUploadResponse::Status201_UploadSessionCreated(models::UploadResponse::new(file.wire())),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn delete_upload(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::DeleteUploadPathParams,
    ) -> std::result::Result<apis::uploads::DeleteUploadResponse, ()> {
        Ok(match self.state.uploads.abort(&path_params.library_id, &path_params.upload_id).await {
            Ok(()) => apis::uploads::DeleteUploadResponse::Status204_UploadSessionDiscarded,
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn get_upload(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::GetUploadPathParams,
    ) -> std::result::Result<apis::uploads::GetUploadResponse, ()> {
        Ok(match self.state.uploads.get(&path_params.library_id, &path_params.upload_id).await {
            Ok(file) => apis::uploads::GetUploadResponse::Status200_UploadSessionState(models::UploadResponse::new(file.wire())),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn write_upload_content(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::WriteUploadContentPathParams,
        query_params: &models::WriteUploadContentQueryParams,
        body: &Bytes,
    ) -> std::result::Result<apis::uploads::WriteUploadContentResponse, ()> {
        Ok(
            match self.state.uploads.write(&path_params.library_id, &path_params.upload_id, query_params.offset, body).await {
                Ok(()) => apis::uploads::WriteUploadContentResponse::Status204_ChunkAccepted,
                Err(error) => ApiError::from(error).into(),
            },
        )
    }
}

impl From<ApiError> for apis::uploads::CommitUploadResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::Conflict => Self::Status409_TheRequestConflictsWithTheCurrentStateOfTheTarget(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::uploads::CreateUploadResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::Conflict => Self::Status409_TheRequestConflictsWithTheCurrentStateOfTheTarget(error.body),
            ApiStatus::InsufficientStorage => Self::Status507_TheDaemonDoesNotHaveEnoughDiskSpace(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::uploads::DeleteUploadResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::uploads::GetUploadResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::uploads::WriteUploadContentResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::BadRequest => Self::Status400_InvalidRequest(error.body),
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            ApiStatus::Conflict => Self::Status409_TheRequestConflictsWithTheCurrentStateOfTheTarget(error.body),
            ApiStatus::InsufficientStorage => Self::Status507_TheDaemonDoesNotHaveEnoughDiskSpace(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

#[cfg(test)]
mod tests {
    use http::StatusCode;
    use serde_json::json;
    use testresult::TestResult;

    use omnius_pxna_engine::service::storage::ArchiveOptions;

    use crate::interface::test_support::*;

    use super::*;

    const UPLOADS: &str = "/api/v1/libraries/photos/uploads";

    struct Client {
        fixture: Fixture,
        router: axum::Router,
        bearer: String,
    }

    impl Client {
        async fn new() -> TestResult<Self> {
            let fixture = fixture(ArchiveOptions::default()).await?;
            let router = router(&fixture);
            let bearer = login(&router).await?;
            Ok(Self { fixture, router, bearer })
        }

        async fn send(&self, method: Method, uri: &str, body: Option<serde_json::Value>) -> TestResult<HttpResponse> {
            send(&self.router, method, uri, &[("authorization", self.bearer.as_str())], body).await
        }

        /// Starts an upload of `size` bytes to `path`, and answers its URI.
        async fn create(&self, path: &str, size: u64) -> TestResult<String> {
            let created = self.send(Method::POST, UPLOADS, Some(json!({"path": path, "size": size}))).await?;
            assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
            let id = created.body["upload"]["id"].as_str().ok_or("missing upload id")?;
            Ok(format!("{UPLOADS}/{id}"))
        }

        fn root(&self) -> &std::path::Path {
            &self.fixture.server.state.conf.libraries[0].path
        }

        fn assert_no_staging_file(&self) -> TestResult {
            for entry in std::fs::read_dir(self.root())? {
                let name = entry?.file_name();
                assert!(!name.to_string_lossy().starts_with(".pxna-tmp-"), "{name:?}");
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn an_upload_resumes_at_the_committed_size_and_publishes_when_complete() -> TestResult {
        let client = Client::new().await?;
        let base = client.create("/upload.bin", 4).await?;
        let write = |offset: u64, bytes: &[u8]| {
            let uri = format!("{base}/content?offset={offset}");
            let bytes = bytes.to_vec();
            let client = &client;
            async move { TestResult::Ok(binary(&client.router, &uri, &client.bearer, bytes).await?.status) }
        };

        assert_eq!(write(1, b"ab").await?, StatusCode::CONFLICT);
        assert_eq!(write(0, b"ab").await?, StatusCode::NO_CONTENT);
        assert_eq!(client.send(Method::GET, &base, None).await?.body["upload"]["committedSize"], 2);
        assert_eq!(client.send(Method::POST, &format!("{base}/commit"), None).await?.status, StatusCode::BAD_REQUEST);
        assert_eq!(write(2, b"cde").await?, StatusCode::BAD_REQUEST);
        assert_eq!(write(2, b"cd").await?, StatusCode::NO_CONTENT);
        assert_eq!(client.send(Method::POST, &format!("{base}/commit"), None).await?.status, StatusCode::CREATED);
        assert_eq!(std::fs::read(client.root().join("upload.bin"))?, b"abcd");
        client.assert_no_staging_file()
    }

    // Data loss: a commit must not replace a file that took the name while the upload ran.
    #[tokio::test]
    async fn a_commit_onto_a_name_taken_since_the_start_is_a_conflict() -> TestResult {
        let client = Client::new().await?;
        let base = client.create("/collision.bin", 0).await?;
        std::fs::write(client.root().join("collision.bin"), b"existing")?;

        assert_eq!(client.send(Method::POST, &format!("{base}/commit"), None).await?.status, StatusCode::CONFLICT);
        assert_eq!(std::fs::read(client.root().join("collision.bin"))?, b"existing");
        client.assert_no_staging_file()
    }

    #[tokio::test]
    async fn an_upload_is_aborted_in_its_own_library_and_leaves_no_file() -> TestResult {
        let client = Client::new().await?;
        let base = client.create("/aborted.bin", 10).await?;

        let elsewhere = base.replace("/photos/", "/videos/");
        assert_eq!(client.send(Method::GET, &elsewhere, None).await?.status, StatusCode::NOT_FOUND);
        assert_eq!(client.send(Method::DELETE, &base, None).await?.status, StatusCode::NO_CONTENT);
        assert!(!client.root().join("aborted.bin").exists());
        client.assert_no_staging_file()
    }
}
