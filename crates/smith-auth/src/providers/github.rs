use async_trait::async_trait;
use serde_json::Value;

use super::oauth_client::OAuthSettings;
use super::{LoginRequest, OAuthClient, Provider, ProviderError, ProviderKind, ProviderUser};
use crate::AuthError;

/// Logs in with GitHub. Create the client ID and secret of an OAuth app at
/// <https://github.com/settings/developers>.
pub struct GitHub {
    client: OAuthClient,
    api: String,
}

impl GitHub {
    /// `return_url` is a page of yours, such as
    /// `https://api.example.com/auth/github/callback`. Register exactly the same one.
    ///
    /// # Errors
    /// Like [`OAuthClient::new`].
    pub fn new(client_id: &str, client_secret: &str, return_url: &str) -> Result<Self, AuthError> {
        Ok(Self {
            client: OAuthClient::new(OAuthSettings {
                client_id,
                client_secret,
                return_url,
                login_page: "https://github.com/login/oauth/authorize",
                token_url: "https://github.com/login/oauth/access_token",
                scopes: "user:email",
            })?,
            api: "https://api.github.com".into(),
        })
    }

    #[cfg(test)]
    pub(super) fn at(client: OAuthClient, api: String) -> Self {
        Self { client, api }
    }
}

#[async_trait]
impl Provider for GitHub {
    fn kind(&self) -> ProviderKind {
        ProviderKind::GitHub
    }

    fn return_url(&self) -> &str {
        self.client.return_url()
    }

    fn login_url(&self, request: &LoginRequest<'_>) -> String {
        self.client.login_url(request, &[])
    }

    async fn fetch_user(&self, code: &str, verifier: &str) -> Result<ProviderUser, ProviderError> {
        let token = self.client.exchange(code, verifier).await?;
        let user = format!("{}/user", self.api);
        let user = self.client.get(&user, &token).await?;
        // The email of the profile does not say whether it is verified.
        let emails = format!("{}/user/emails", self.api);
        let emails = self.client.get(&emails, &token).await?;
        read(&user, &emails)
    }
}

fn read(user: &Value, emails: &Value) -> Result<ProviderUser, ProviderError> {
    // Not `login`, which can be changed and then taken by someone else.
    let id = user["id"].as_u64();
    let id = id.ok_or_else(|| ProviderError::Failed("no `id`".into()))?;
    let mut emails = emails.as_array().into_iter().flatten();
    let primary = emails.find(|email| email["primary"] == true && email["verified"] == true);
    let email = primary.and_then(|email| email["email"].as_str());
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
    fn only_trusts_the_verified_primary_email() {
        let user = json!({ "id": 7, "login": "ana", "email": "profile@x.test" });
        let email = |primary: bool, verified: bool| {
            let emails = json!([
                { "email": "other@x.test", "primary": false, "verified": true },
                { "email": "ana@x.test", "primary": primary, "verified": verified },
            ]);
            read(&user, &emails).unwrap().verified_email
        };
        assert_eq!(email(true, true).as_deref(), Some("ana@x.test"));
        assert!(email(true, false).is_none() && email(false, true).is_none());
        assert_eq!(read(&user, &Value::Null).unwrap().id, "7");
        assert!(read(&json!({ "login": "ana" }), &json!([])).is_err());
    }
}
