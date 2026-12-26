use actix_web::{
    HttpResponse, ResponseError,
    http::{StatusCode, header},
};
use thiserror::Error;

use crate::{MailError, Permission, ProviderError, StoreError};

/// Errors produced by authentication and authorization.
///
/// Converts into a JSON `{"message": "...", "code": "..."}` response. The message is for
/// people, the [`code`](Self::code) for programs. Server errors are logged and hidden
/// behind a generic message.
#[derive(Debug, Error)]
pub enum AuthError {
    #[error("{0}")]
    Unauthorized(&'static str),
    #[error("{0}")]
    Forbidden(String),
    /// Unacceptable input, such as a password that is too short.
    #[error("{0}")]
    Invalid(&'static str),
    #[error("password must have at least {min} characters")]
    PasswordTooShort { min: usize },
    #[error("{0}")]
    NotFound(&'static str),
    #[error("username is already taken")]
    UsernameTaken,
    #[error("email is already in use")]
    EmailTaken,
    /// Someone logs in with a provider, and their email has an account already.
    #[error("you already have an account with this email, log in to it and connect the provider")]
    AccountExists,
    /// The account at the provider belongs to another user, or this user has connected
    /// another one.
    #[error("already in use, disconnect the other one first")]
    ProviderInUse,
    #[error("this account is blocked")]
    Blocked,
    /// The user is logged in, but this needs a verified email.
    #[error("verify your email first")]
    EmailNotVerified,
    #[error("too many attempts, try again later")]
    TooManyAttempts {
        /// Seconds to wait, also sent as the `Retry-After` header.
        retry_after: u64,
    },
    #[error("JWT_SECRET is not set")]
    MissingSecret,
    #[error("the JWT secret must be at least {min} bytes long")]
    WeakSecret { min: usize },
    #[error("no encryption key configured")]
    MissingEncryptionKey,
    #[error("could not sign token: {0}")]
    Signing(#[source] jsonwebtoken::errors::Error),
    #[error("password hashing failed: {0}")]
    Password(#[from] bcrypt::BcryptError),
    #[error("{0}")]
    Encryption(&'static str),
    #[error("call Accounts::with_email to send emails")]
    EmailNotConfigured,
    #[error("call Accounts::with_teams to use teams")]
    TeamsNotConfigured,
    #[error("call Accounts::with_providers to log in with other providers")]
    ProvidersNotConfigured,
    #[error("call Accounts::with_two_factor to use two-factor login")]
    TwoFactorNotConfigured,
    #[error("provider: {0}")]
    Provider(#[from] ProviderError),
    #[error("could not send email: {0}")]
    Mail(#[from] MailError),
    #[error("store error: {0}")]
    Store(#[from] StoreError),
    #[error("{0}")]
    Internal(String),
}

impl AuthError {
    pub(crate) fn missing(permission: Permission) -> Self {
        Self::Forbidden(format!("requires the permission `{}`", permission.as_str()))
    }

    /// A name for the kind of error that never changes, so a page can react to it or
    /// translate it. It tells no more than the message.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unauthorized(_) => "unauthorized",
            Self::Forbidden(_) => "forbidden",
            Self::Invalid(_) => "invalid",
            Self::PasswordTooShort { .. } => "password_too_short",
            Self::NotFound(_) => "not_found",
            Self::UsernameTaken => "username_taken",
            Self::EmailTaken => "email_taken",
            Self::AccountExists => "account_exists",
            Self::ProviderInUse => "provider_in_use",
            Self::Blocked => "blocked",
            Self::EmailNotVerified => "email_not_verified",
            Self::TooManyAttempts { .. } => "too_many_attempts",
            Self::Provider(ProviderError::Rejected) => "provider_rejected",
            Self::Provider(ProviderError::Failed(_)) => "provider_failed",
            _ => "internal",
        }
    }
}

impl ResponseError for AuthError {
    fn status_code(&self) -> StatusCode {
        match self {
            Self::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) | Self::Blocked | Self::EmailNotVerified => StatusCode::FORBIDDEN,
            Self::Invalid(_) | Self::PasswordTooShort { .. } => StatusCode::BAD_REQUEST,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::UsernameTaken | Self::EmailTaken | Self::AccountExists | Self::ProviderInUse => {
                StatusCode::CONFLICT
            }
            Self::Provider(ProviderError::Rejected) => StatusCode::BAD_REQUEST,
            Self::Provider(ProviderError::Failed(_)) => StatusCode::BAD_GATEWAY,
            Self::TooManyAttempts { .. } => StatusCode::TOO_MANY_REQUESTS,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn error_response(&self) -> HttpResponse {
        let status = self.status_code();
        let message = if status.is_server_error() {
            tracing::error!(error = %self, "authentication error");
            "internal server error".to_string()
        } else {
            self.to_string()
        };
        let mut response = HttpResponse::build(status);
        if let Self::TooManyAttempts { retry_after } = self {
            response.insert_header((header::RETRY_AFTER, retry_after.to_string()));
        }
        response.json(serde_json::json!({ "message": message, "code": self.code() }))
    }
}
