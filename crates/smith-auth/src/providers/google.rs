use async_trait::async_trait;
use serde_json::Value;

use super::oauth_client::OAuthSettings;
use super::{LoginRequest, OAuthClient, Provider, ProviderError, ProviderKind, ProviderUser};
use crate::AuthError;

/// Logs in with Google. Create the client ID and secret at
/// <https://console.cloud.google.com/apis/credentials>, for a web application.
pub struct Google {
    client: OAuthClient,
    user_url: String,
}

impl Google {
    /// `return_url` is a page of yours, such as
    /// `https://api.example.com/auth/google/callback`. Register exactly the same one.
    ///
    /// # Errors
    /// Like [`OAuthClient::new`].
    pub fn new(client_id: &str, client_secret: &str, return_url: &str) -> Result<Self, AuthError> {
        Ok(Self {
            client: OAuthClient::new(OAuthSettings {
                client_id,
                client_secret,
                return_url,
                login_page: "https://accounts.google.com/o/oauth2/v2/auth",
                token_url: "https://oauth2.googleapis.com/token",
                scopes: "openid email",
            })?,
            user_url: "https://openidconnect.googleapis.com/v1/userinfo".into(),
        })
    }

    #[cfg(test)]
    pub(super) fn at(client: OAuthClient, user_url: String) -> Self {
        Self { client, user_url }
    }
}

#[async_trait]
impl Provider for Google {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Google
    }

    fn return_url(&self) -> &str {
        self.client.return_url()
    }

    fn login_url(&self, request: &LoginRequest<'_>) -> String {
        // Many people have several accounts.
        let choose = [("prompt", "select_account")];
        self.client.login_url(request, &choose)
    }

    async fn fetch_user(&self, code: &str, verifier: &str) -> Result<ProviderUser, ProviderError> {
        // It comes from Google directly, so there is no signature to check.
        let token = self.client.exchange(code, verifier).await?;
        read(&self.client.get(&self.user_url, &token).await?)
    }
}

fn read(user: &Value) -> Result<ProviderUser, ProviderError> {
    let id = user["sub"].as_str();
    let id = id.ok_or_else(|| ProviderError::Failed("no `sub`".into()))?;
    let verified = user["email_verified"] == true;
    let email = user["email"].as_str().filter(|_| verified);
    Ok(ProviderUser {
        id: id.to_string(),
        verified_email: email.map(str::to_string),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_trusts_verified_emails() {
        let email = |verified: Value| {
            let user = json!({ "sub": "1", "email": "a@x.test", "email_verified": verified });
            read(&user).unwrap().verified_email
        };
        assert_eq!(email(json!(true)).as_deref(), Some("a@x.test"));
        for not_verified in [json!(false), Value::Null, json!("false"), json!("true")] {
            assert!(email(not_verified).is_none());
        }
        assert!(read(&json!({ "email": "a@x.test" })).is_err());
    }
}
