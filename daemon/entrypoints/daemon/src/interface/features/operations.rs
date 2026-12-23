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
impl apis::operations::Operations for ApiServer {
    type Claims = Claims;

    async fn cancel_operation(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::CancelOperationPathParams,
    ) -> std::result::Result<apis::operations::CancelOperationResponse, ()> {
        Ok(match self.state.operations.cancel(&path_params.operation_id) {
            Ok(operation) => apis::operations::CancelOperationResponse::Status202_CancellationRequested(models::OperationResponse::new(operation.wire())),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn get_operation(
        &self,
        method: &Method,
        host: &Host,
        cookies: &CookieJar,
        claims: &Self::Claims,
        path_params: &models::GetOperationPathParams,
    ) -> std::result::Result<apis::operations::GetOperationResponse, ()> {
        Ok(match self.state.operations.get(&path_params.operation_id) {
            Ok(operation) => apis::operations::GetOperationResponse::Status200_OperationState(models::OperationResponse::new(operation.wire())),
            Err(error) => ApiError::from(error).into(),
        })
    }

    async fn list_operations(&self, method: &Method, host: &Host, cookies: &CookieJar, claims: &Self::Claims) -> std::result::Result<apis::operations::ListOperationsResponse, ()> {
        Ok(apis::operations::ListOperationsResponse::Status200_KnownOperations(models::OperationList::new(
            self.state.operations.list().iter().map(Wire::wire).collect(),
        )))
    }
}

impl From<ApiError> for apis::operations::CancelOperationResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::operations::GetOperationResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            ApiStatus::NotFound => Self::Status404_ResourceNotFound(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}

impl From<ApiError> for apis::operations::ListOperationsResponse {
    fn from(error: ApiError) -> Self {
        match error.status {
            ApiStatus::Unauthorized => Self::Status401_MissingOrInvalidAuthentication(error.body),
            _ => Self::Status500_InternalServerError(error.body),
        }
    }
}
