use async_trait::async_trait;
use axum_extra::extract::CookieJar;
use headers::Host;
use http::Method;

use omnius_pxna_interface::{apis, models};

use crate::{
    interface::error::{ApiError, ApiStatus},
    interface::{ApiServer, session::Claims, wire::Wire},
};

#[allow(unused_variables)]
#[async_trait]
impl apis::libraries::Libraries for ApiServer {
    type Claims = Claims;

    async fn get_library(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::GetLibraryPathParams,
    ) -> std::result::Result<apis::libraries::GetLibraryResponse, ()> {
        Ok(match self.state.library.get_library(&path_params.library_id) {
            Ok(library) => apis::libraries::GetLibraryResponse::Status200_LibraryMetadata(models::LibraryResponse::new(library.wire())),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn list_libraries(&self, method: &Method, host: &Host, cookies: &CookieJar, claims: &Self::Claims) -> std::result::Result<apis::libraries::ListLibrariesResponse, ()> {
        let libraries = self.state.library.list_libraries().iter().map(Wire::wire).collect();
        Ok(apis::libraries::ListLibrariesResponse::Status200_AvailableLibraries(models::LibraryList::new(libraries)))
    }
}

impl From<ApiError> for apis::libraries::GetLibraryResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::Forbidden => Self::Status403_TheRequestedResourceCannotBeAccessedOrWritten(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            // 契約に 400、409、504 はなく、id の照合だけで起きることもない。
            ApiStatus::BadRequest
            | ApiStatus::Conflict
            | ApiStatus::RangeNotSatisfiable
            | ApiStatus::GatewayTimeout
            | ApiStatus::PayloadTooLarge
            | ApiStatus::InsufficientStorage
            | ApiStatus::Gone
            | ApiStatus::InternalServerError => Self::Status500_InternalServerError(error.body),
        }
    }
}
