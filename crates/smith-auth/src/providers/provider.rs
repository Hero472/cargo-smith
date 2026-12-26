use async_trait::async_trait;
use thiserror::Error;
use url::Url;

use super::ProviderKind;
use crate::stores::IdentityStore;
use crate::{Accounts, AuthError};

/// Confirms who a user is. With the `oauth` feature there are `Google`, `GitHub` and
/// `Discord`.
///
/// To add another one, implement this with the help of `OAuthClient`, which does the
/// requests. `state`, PKCE and everything else about security is done for you.
#[async_trait]
pub trait Provider: Send + Sync + 'static {
    fn kind(&self) -> ProviderKind;

    /// Where the provider sends the user back to. Each provider needs its own.
    fn return_url(&self) -> &str;

    /// The page of the provider where the user logs in. It must contain both values of
    /// the request.
    fn login_url(&self, request: &LoginRequest<'_>) -> String;

    /// Exchanges the code that came back for the user. The `verifier` proves that the
    /// login was started here.
    async fn fetch_user(&self, code: &str, verifier: &str) -> Result<ProviderUser, ProviderError>;
}

/// What to put in the address of the login page.
#[derive(Debug, Clone, Copy)]
pub struct LoginRequest<'a> {
    /// The `state` parameter.
    pub state: &'a str,
    /// The `code_challenge` parameter. Its `code_challenge_method` is `S256`.
    pub code_challenge: &'a str,
}

/// A user as the provider knows them.
#[derive(Debug, Clone)]
pub struct ProviderUser {
    /// Must never change or be given to someone else. An email or a username does not
    /// qualify.
    pub id: String,
    /// **Only if the provider says that it is verified.** Otherwise `None`, or people
    /// could register with the email of someone else.
    pub verified_email: Option<String>,
}

#[derive(Debug, Error)]
pub enum ProviderError {
    /// The code is wrong, expired or was used already.
    #[error("the provider rejected the code")]
    Rejected,
    /// The provider did not answer as expected. It is logged, so it must not contain
    /// secrets.
    #[error("{0}")]
    Failed(String),
}

pub(crate) struct ProviderSettings {
    pub(crate) store: Box<dyn IdentityStore>,
    providers: Vec<Box<dyn Provider>>,
}

impl ProviderSettings {
    pub(super) fn find(&self, name: &str) -> Option<&dyn Provider> {
        let mut providers = self.providers.iter();
        let found = providers.find(|provider| provider.kind().as_str() == name);
        found.map(|provider| &**provider)
    }

    pub(super) fn get(&self, kind: ProviderKind) -> Result<&dyn Provider, AuthError> {
        self.find(kind.as_str())
            .ok_or(AuthError::NotFound("unknown provider"))
    }
}

impl Accounts {
    /// Lets users log in with other providers. Without one, there is nothing to set up.
    ///
    /// ```
    /// # #[cfg(feature = "oauth")]
    /// # fn example(accounts: smith_auth::Accounts, secret: &str) -> Result<(), smith_auth::AuthError> {
    /// use smith_auth::{GitHub, Google, MemoryIdentities};
    ///
    /// let google = Google::new("id", secret, "https://api.example.com/auth/google/callback")?;
    /// let github = GitHub::new("id", secret, "https://api.example.com/auth/github/callback")?;
    /// let accounts = accounts.with_providers(
    ///     MemoryIdentities::default(),
    ///     vec![Box::new(google), Box::new(github)],
    /// )?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    /// [`AuthError::Internal`] if two providers have the same name or return address, or
    /// an address does not use HTTPS. Only `localhost` may do without.
    pub fn with_providers(
        mut self,
        store: impl IdentityStore,
        providers: Vec<Box<dyn Provider>>,
    ) -> Result<Self, AuthError> {
        for (i, provider) in providers.iter().enumerate() {
            let (name, address) = (provider.kind().as_str(), provider.return_url());
            let problem = |text: &str| Err(AuthError::Internal(format!("{name}: {text}")));
            let valid = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
            if name.is_empty() || !name.chars().all(valid) {
                return problem("a name can have lowercase letters, digits and `-`");
            }
            if !is_https(address) && !is_local(address) {
                return problem("the return address must start with https://");
            }
            for other in &providers[..i] {
                if other.kind().as_str() == name {
                    return problem("this provider was added twice");
                }
                // Otherwise the answer of one could pass for that of another.
                if other.return_url() == address {
                    return problem("each provider needs its own return address");
                }
            }
        }
        self.providers = Some(std::sync::Arc::new(ProviderSettings {
            store: Box::new(store),
            providers,
        }));
        Ok(self)
    }

    /// The providers from [`with_providers`](Self::with_providers), for example to show a
    /// button for each. Empty without them.
    pub fn available_providers(&self) -> Vec<ProviderKind> {
        let providers = self.providers.iter().flat_map(|s| &s.providers);
        providers.map(|provider| provider.kind()).collect()
    }

    /// Finds a provider by its name, for example from a route like `/auth/{provider}`.
    ///
    /// # Errors
    /// [`AuthError::NotFound`] if there is no such provider.
    pub fn find_provider(&self, name: &str) -> Result<ProviderKind, AuthError> {
        let found = self.provider_settings()?.find(name);
        found
            .map(Provider::kind)
            .ok_or(AuthError::NotFound("unknown provider"))
    }

    pub(super) fn provider_settings(&self) -> Result<&ProviderSettings, AuthError> {
        self.providers
            .as_deref()
            .ok_or(AuthError::ProvidersNotConfigured)
    }
}

pub(super) fn is_https(address: &str) -> bool {
    Url::parse(address).is_ok_and(|url| url.scheme() == "https")
}

/// Whether it is on this computer, for development.
pub(super) fn is_local(address: &str) -> bool {
    let local = |url: Url| {
        let host = url.host_str();
        url.scheme() == "http" && matches!(host, Some("localhost" | "127.0.0.1" | "[::1]"))
    };
    Url::parse(address).is_ok_and(local)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemoryIdentities;
    use crate::accounts::test_utils::accounts;
    use crate::providers::test_utils::FakeProvider;

    #[test]
    fn rejects_unsafe_settings() {
        use ProviderKind::{Custom, Google};
        let works = |providers: &[(ProviderKind, &str)]| {
            let providers = providers
                .iter()
                .map(|(kind, url)| Box::new(FakeProvider::new(*kind, url)) as Box<dyn Provider>);
            let providers = providers.collect();
            let result = accounts().with_providers(MemoryIdentities::default(), providers);
            result.is_ok()
        };
        let (a, b) = ("https://x.test/a", "https://x.test/b");
        assert!(works(&[(Google, a), (Custom("gitlab"), b)]));
        assert!(works(&[(Google, "http://localhost:8080/a")]));

        assert!(!works(&[(Google, a), (Custom("google"), b)]));
        assert!(!works(&[(Google, a), (Custom("gitlab"), a)]));
        assert!(!works(&[(Custom("git/lab"), a)]));
        for url in ["http://x.test/a", "http://localhost.evil.test", "/a", ""] {
            assert!(!works(&[(Google, url)]), "{url}");
        }
    }
}
