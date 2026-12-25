use std::time::Duration;

use reqwest::{Client, Response, header, redirect};
use serde::Deserialize;
use serde_json::Value;
use url::Url;

use super::provider::{is_https, is_local};
use super::{LoginRequest, ProviderError};
use crate::AuthError;

const TIMEOUT: Duration = Duration::from_secs(10);

/// How to reach a provider that uses OAuth 2.0.
#[derive(Clone, Copy)]
pub struct OAuthSettings<'a> {
    pub client_id: &'a str,
    pub client_secret: &'a str,
    /// Exactly as you registered it at the provider.
    pub return_url: &'a str,
    /// Where users log in: the authorization endpoint.
    pub login_page: &'a str,
    /// Where codes are exchanged: the token endpoint.
    pub token_url: &'a str,
    /// What to ask for, separated by spaces.
    pub scopes: &'a str,
}

/// Does the requests to a provider that uses OAuth 2.0 with PKCE. For your own
/// [`Provider`](crate::Provider)s:
///
/// ```
/// use smith_auth::{
///     AuthError, LoginRequest, OAuthClient, OAuthSettings, Provider, ProviderError,
///     ProviderKind, ProviderUser, async_trait,
/// };
///
/// struct GitLab(OAuthClient);
///
/// impl GitLab {
///     fn new(client_id: &str, client_secret: &str, return_url: &str) -> Result<Self, AuthError> {
///         Ok(Self(OAuthClient::new(OAuthSettings {
///             client_id,
///             client_secret,
///             return_url,
///             login_page: "https://gitlab.com/oauth/authorize",
///             token_url: "https://gitlab.com/oauth/token",
///             scopes: "openid email",
///         })?))
///     }
/// }
///
/// #[async_trait]
/// impl Provider for GitLab {
///     fn kind(&self) -> ProviderKind {
///         ProviderKind::Custom("gitlab")
///     }
///
///     fn return_url(&self) -> &str {
///         self.0.return_url()
///     }
///
///     fn login_url(&self, request: &LoginRequest<'_>) -> String {
///         self.0.login_url(request, &[])
///     }
///
///     async fn fetch_user(&self, code: &str, verifier: &str) -> Result<ProviderUser, ProviderError> {
///         let token = self.0.exchange(code, verifier).await?;
///         let user = self.0.get("https://gitlab.com/oauth/userinfo", &token).await?;
///         let verified = user["email_verified"] == true;
///         let email = user["email"].as_str().filter(|_| verified);
///         Ok(ProviderUser {
///             id: user["sub"].as_str().unwrap_or_default().to_string(),
///             verified_email: email.map(str::to_string),
///         })
///     }
/// }
/// ```
pub struct OAuthClient {
    http: Client,
    client_id: String,
    client_secret: String,
    return_url: String,
    login_page: Url,
    token_url: String,
    scopes: String,
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: Option<String>,
    error: Option<String>,
}

impl OAuthClient {
    /// # Errors
    /// [`AuthError::Internal`] if the ID or the secret is empty, or an address of the
    /// provider does not use HTTPS.
    pub fn new(settings: OAuthSettings<'_>) -> Result<Self, AuthError> {
        let problem = |text: &str| AuthError::Internal(format!("OAuth: {text}"));
        if settings.client_id.is_empty() || settings.client_secret.is_empty() {
            return Err(problem("the client ID and secret are required"));
        }
        for address in [settings.login_page, settings.token_url] {
            if !is_https(address) && !is_local(address) {
                return Err(problem("the provider must use https://"));
            }
        }
        let http = Client::builder()
            .timeout(TIMEOUT)
            // A redirect could send the secret somewhere else.
            .redirect(redirect::Policy::none())
            .user_agent("smith-auth")
            .build();
        Ok(Self {
            http: http.map_err(|e| problem(&e.to_string()))?,
            client_id: settings.client_id.to_string(),
            client_secret: settings.client_secret.to_string(),
            return_url: settings.return_url.to_string(),
            login_page: Url::parse(settings.login_page).map_err(|e| problem(&e.to_string()))?,
            token_url: settings.token_url.to_string(),
            scopes: settings.scopes.to_string(),
        })
    }

    pub fn return_url(&self) -> &str {
        &self.return_url
    }

    /// The address of the login page, with `extra` parameters.
    pub fn login_url(&self, request: &LoginRequest<'_>, extra: &[(&str, &str)]) -> String {
        let mut url = self.login_page.clone();
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", &self.return_url)
            .append_pair("scope", &self.scopes)
            .append_pair("state", request.state)
            .append_pair("code_challenge", request.code_challenge)
            .append_pair("code_challenge_method", "S256")
            .extend_pairs(extra);
        url.into()
    }

    /// Exchanges a code for an access token. Use it to ask who the user is, and do not
    /// store it.
    pub async fn exchange(&self, code: &str, verifier: &str) -> Result<String, ProviderError> {
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &self.return_url),
            ("client_id", &self.client_id),
            ("client_secret", &self.client_secret),
            ("code_verifier", verifier),
        ];
        let request = self.http.post(&self.token_url).form(&form);
        let request = request.header(header::ACCEPT, "application/json");
        let response = request.send().await.map_err(failed)?;
        let status = response.status();
        // GitHub reports errors with a 200.
        let answer: TokenAnswer = response.json().await.map_err(failed)?;
        match (answer.access_token, answer.error.as_deref()) {
            (Some(token), None) if status.is_success() => Ok(token),
            (_, Some("invalid_grant" | "bad_verification_code")) => Err(ProviderError::Rejected),
            (_, error) => Err(ProviderError::Failed(format!(
                "no token, status {status}, error {error:?}"
            ))),
        }
    }

    /// Requests JSON from the provider with an access token.
    pub async fn get(&self, address: &str, access_token: &str) -> Result<Value, ProviderError> {
        if !is_https(address) && !is_local(address) {
            return Err(ProviderError::Failed("must use https://".into()));
        }
        let request = self.http.get(address).bearer_auth(access_token);
        let request = request.header(header::ACCEPT, "application/json");
        let response = request.send().await.map_err(failed)?;
        if !response.status().is_success() {
            return Err(unexpected(&response));
        }
        response.json().await.map_err(failed)
    }
}

fn unexpected(response: &Response) -> ProviderError {
    ProviderError::Failed(format!("status {}", response.status()))
}

fn failed(err: reqwest::Error) -> ProviderError {
    ProviderError::Failed(err.without_url().to_string())
}
