use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};

/// What a token may be used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TokenType {
    /// Authenticates requests.
    Access,
    /// Can only be exchanged for a new token pair.
    Refresh,
}

/// JWT claims payload with subject, issued-at, expiration, and custom data.
///
/// [`CurrentUser`](crate::CurrentUser) takes its name and role from `data.username`
/// and `data.role`.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct Claims<T = serde_json::Value> {
    /// Subject (whom the token refers to)
    pub sub: String,
    /// Issued at (timestamp)
    pub iat: usize,
    /// Expiration time (timestamp)
    pub exp: usize,
    /// Whether this is an access or a refresh token
    pub token_type: TokenType,
    /// Issuer: who created the token. See
    /// [`AuthService::with_issuer`](crate::AuthService::with_issuer)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iss: Option<String>,
    /// Audience: which app it is for. See
    /// [`AuthService::with_audience`](crate::AuthService::with_audience)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aud: Option<String>,
    /// The login these tokens belong to, if they were issued by
    /// [`Accounts`](crate::Accounts)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<String>,
    /// Identifies a single-use refresh token
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jti: Option<String>,
    /// Custom claims data
    pub data: T,
}

impl<T> Claims<T> {
    /// Creates claims that are issued now and expire after `ttl`.
    pub fn with_expiration(sub: String, token_type: TokenType, data: T, ttl: Duration) -> Self {
        let now = Utc::now();
        Self {
            sub,
            iat: usize::try_from(now.timestamp()).unwrap_or(0),
            exp: usize::try_from((now + ttl).timestamp()).unwrap_or(0),
            token_type,
            iss: None,
            aud: None,
            sid: None,
            jti: None,
            data,
        }
    }
}
