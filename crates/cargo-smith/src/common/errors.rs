//! Application error type with HTTP status code mapping.

use actix_web::{
    HttpResponse, ResponseError,
    http::{StatusCode, header},
};
use smith_auth::{AuthError, MailError};
use thiserror::Error;

use crate::common::response::ApiResponse;
use crate::database::DbError;

/// Application-level error type with HTTP status mapping.
///
/// Returned from a handler, it becomes a JSON `{"message": "..."}` response.
/// Details of 5xx errors are logged, not sent to the client.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("{0}")]
    Unauthorized(&'static str),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    BadRequest(String),
    #[error("{0}")]
    Internal(String),
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Database(#[from] DbError),
}

/// For handlers that send an email with `?`.
impl From<MailError> for AppError {
    fn from(err: MailError) -> Self {
        Self::Auth(err.into())
    }
}

impl ResponseError for AppError {
    fn status_code(&self) -> StatusCode {
        match self {
            Self::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::NotFound(_) | Self::Database(DbError::NotFound(_)) => StatusCode::NOT_FOUND,
            Self::BadRequest(_) | Self::Database(DbError::InvalidId(_)) => StatusCode::BAD_REQUEST,
            Self::Auth(err) => err.status_code(),
            Self::Internal(_) | Self::Database(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn error_response(&self) -> HttpResponse {
        let status = self.status_code();
        let message = if status.is_server_error() {
            tracing::error!(error = %self, "request failed");
            "internal server error".to_string()
        } else {
            self.to_string()
        };
        let mut response = HttpResponse::build(status);
        if let Self::Auth(AuthError::TooManyAttempts { retry_after }) = self {
            response.insert_header((header::RETRY_AFTER, retry_after.to_string()));
        }
        response.json(ApiResponse::<()>::err(status, message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::body::to_bytes;

    #[actix_web::test]
    async fn server_errors_hide_details() {
        let err = AppError::from(DbError::Connection("mongodb://user:pw@host".into()));
        let response = err.error_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = to_bytes(response.into_body()).await.unwrap();
        assert_eq!(body, r#"{"message":"internal server error"}"#);
    }

    #[test]
    fn maps_nested_errors() {
        let status = |e: AppError| e.status_code();
        assert_eq!(status(AuthError::Unauthorized("x").into()), 401);
        assert_eq!(status(DbError::InvalidId("x".into()).into()), 400);
        assert_eq!(status(DbError::NotFound("x".into()).into()), 404);
    }
}
