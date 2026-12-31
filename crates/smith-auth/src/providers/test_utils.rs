use std::sync::Mutex;

use actix_web::HttpRequest;
use actix_web::cookie::Cookie;
use actix_web::test::TestRequest;
use async_trait::async_trait;
use url::Url;

use super::login::code_challenge;
use super::{
    LoginRequest, Provider, ProviderAnswer, ProviderError, ProviderKind, ProviderLogin,
    ProviderStart, ProviderUser,
};
use crate::common::lock;
use crate::{
    Accounts, AccountsBuilder, AccountsConfig, AuthError, MemoryIdentities, MemorySessions,
    MemoryUsers, UserStore,
};

/// Accepts codes like `id:email`, from logins that it saw start.
pub struct FakeProvider {
    kind: ProviderKind,
    return_url: String,
    challenges: Mutex<Vec<String>>,
}

impl FakeProvider {
    pub fn new(kind: ProviderKind, return_url: &str) -> Self {
        Self {
            kind,
            return_url: return_url.into(),
            challenges: Mutex::default(),
        }
    }
}

#[async_trait]
impl Provider for FakeProvider {
    fn kind(&self) -> ProviderKind {
        self.kind
    }

    fn return_url(&self) -> &str {
        &self.return_url
    }

    fn login_url(&self, request: &LoginRequest<'_>) -> String {
        lock(&self.challenges).push(request.code_challenge.into());
        format!("https://fake.test/login?state={}", request.state)
    }

    async fn fetch_user(&self, code: &str, verifier: &str) -> Result<ProviderUser, ProviderError> {
        let known = lock(&self.challenges).contains(&code_challenge(verifier));
        assert!(known, "wrong verifier");
        let (id, email) = code.split_once(':').ok_or(ProviderError::Rejected)?;
        Ok(ProviderUser {
            id: id.into(),
            verified_email: Some(email.into()).filter(|email: &String| !email.is_empty()),
        })
    }
}

pub fn setup() -> Accounts {
    setup_with(AccountsConfig::default())
}

/// With Google and GitHub.
pub fn setup_with(config: AccountsConfig) -> Accounts {
    setup_users(MemoryUsers::default(), config)
}

pub fn setup_users(users: impl UserStore, config: AccountsConfig) -> Accounts {
    setup_builder(users, config).build().unwrap()
}

/// To turn on more than Google and GitHub.
pub fn setup_builder(users: impl UserStore, config: AccountsConfig) -> AccountsBuilder {
    let providers = [ProviderKind::Google, ProviderKind::GitHub].map(|kind| {
        let url = format!("https://app.test/auth/{}/callback", kind.as_str());
        Box::new(FakeProvider::new(kind, &url)) as Box<dyn Provider>
    });
    Accounts::builder(users, MemorySessions::default())
        .with_config(config)
        .with_providers(MemoryIdentities::default(), providers.into())
}

/// A browser that was sent to a provider.
pub struct Browser {
    pub state: String,
    pub cookie: Option<Cookie<'static>>,
}

impl From<ProviderStart> for Browser {
    fn from(start: ProviderStart) -> Self {
        let url = Url::parse(&start.url).unwrap();
        let state = url.query_pairs().find(|(name, _)| name == "state");
        Self {
            state: state.unwrap().1.into_owned(),
            cookie: Some(start.cookie),
        }
    }
}

impl Browser {
    pub async fn start(accounts: &Accounts, kind: ProviderKind) -> Self {
        let start = accounts.start_provider_login(kind, None).await;
        start.unwrap().into()
    }

    pub async fn log_in(
        accounts: &Accounts,
        kind: ProviderKind,
        profile: &str,
    ) -> Result<ProviderLogin, AuthError> {
        let browser = Self::start(accounts, kind).await;
        browser.finish(accounts, kind, profile).await
    }

    pub async fn finish(
        &self,
        accounts: &Accounts,
        kind: ProviderKind,
        profile: &str,
    ) -> Result<ProviderLogin, AuthError> {
        let answer = ProviderAnswer {
            code: Some(profile.into()),
            state: Some(self.state.clone()),
            error: None,
        };
        let req = self.request();
        accounts.finish_provider_login(kind, &answer, &req).await
    }

    pub fn request(&self) -> HttpRequest {
        let mut req = TestRequest::default();
        if let Some(cookie) = &self.cookie {
            req = req.cookie(cookie.clone());
        }
        req.to_http_request()
    }
}
