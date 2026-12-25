use async_trait::async_trait;
use serde_json::Value;

use super::oauth_client::OAuthSettings;
use super::{LoginRequest, OAuthClient, Provider, ProviderError, ProviderKind, ProviderUser};
use crate::AuthError;

/// Logs in with Discord. Create the client ID and secret at
/// <https://discord.com/developers/applications>.
pub struct Discord {
    client: OAuthClient,
    user_url: String,
}

impl Discord {
    /// `return_url` is a page of yours, such as
    /// `https://api.example.com/auth/discord/callback`. Register exactly the same one.
    ///
    /// # Errors
    /// Like [`OAuthClient::new`].
    pub fn new(client_id: &str, client_secret: &str, return_url: &str) -> Result<Self, AuthError> {
        Ok(Self {
            client: OAuthClient::new(OAuthSettings {
                client_id,
                client_secret,
                return_url,
                login_page: "https://discord.com/oauth2/authorize",
                token_url: "https://discord.com/api/oauth2/token",
                scopes: "identify email",
            })?,
            user_url: "https://discord.com/api/users/@me".into(),
        })
    }

    #[cfg(test)]
    pub(super) fn at(client: OAuthClient, user_url: String) -> Self {
        Self { client, user_url }
    }
}

#[async_trait]
impl Provider for Discord {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Discord
    }

    fn return_url(&self) -> &str {
        self.client.return_url()
    }

    fn login_url(&self, request: &LoginRequest<'_>) -> String {
        self.client.login_url(request, &[])
    }

    async fn fetch_user(&self, code: &str, verifier: &str) -> Result<ProviderUser, ProviderError> {
        let token = self.client.exchange(code, verifier).await?;
        read(&self.client.get(&self.user_url, &token).await?)
    }
}

fn read(user: &Value) -> Result<ProviderUser, ProviderError> {
    let id = user["id"].as_str();
    let id = id.ok_or_else(|| ProviderError::Failed("no `id`".into()))?;
    let verified = user["verified"] == true;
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
            let user = json!({ "id": "1", "email": "a@x.test", "verified": verified });
            read(&user).unwrap().verified_email
        };
        assert_eq!(email(json!(true)).as_deref(), Some("a@x.test"));
        assert!(email(json!(false)).is_none() && email(Value::Null).is_none());
        assert!(read(&json!({ "username": "ana" })).is_err());
    }
}
