use std::net::IpAddr;
use std::sync::Once;

use actix_web::middleware::DefaultHeaders;
use actix_web::{HttpRequest, Route, web};

use super::login_required::{Access, LoginRequired};
use super::{account, answers, email, login, providers, two_factor};
use crate::{Accounts, AuthService, CrossOriginProtection, SessionConfig, client_ip_behind};

/// Ready-made routes for everything that is turned on in [`Accounts`], with JSON answers.
///
/// ```
/// use actix_web::{App, web};
/// use smith_auth::{Accounts, AuthRoutes, CurrentUser, SessionConfig};
///
/// async fn my_notes(user: CurrentUser) -> String {
///     format!("the notes of {}", user.id)
/// }
///
/// # fn example(accounts: Accounts) {
/// let auth = AuthRoutes::cookies(accounts, SessionConfig::default());
/// let app = App::new()
///     .service(web::scope("/auth").configure(auth.routes()))
///     .service(
///         web::scope("/notes")
///             .wrap(auth.login_required())
///             .route("", web::get().to(my_notes)),
///     );
/// # let _ = app;
/// # }
/// ```
///
/// The guide "Ready-made routes" lists them. If you need one to be different, write your
/// own with [`Accounts`], which does all the work here too.
#[derive(Clone)]
pub struct AuthRoutes {
    pub(super) accounts: Accounts,
    pub(super) logins: Logins,
    pub(super) after_provider: String,
    allowed_origins: Vec<String>,
    proxies: usize,
}

/// How users stay logged in.
#[derive(Clone)]
pub(super) enum Logins {
    Cookies(SessionConfig),
    Tokens(Box<AuthService>),
}

impl AuthRoutes {
    /// For websites. The browser keeps the login in a cookie that JavaScript cannot read,
    /// and requests from other websites are refused.
    pub fn cookies(accounts: Accounts, config: SessionConfig) -> Self {
        Self::new(accounts, Logins::Cookies(config))
    }

    /// For mobile apps and other programs, which keep the tokens themselves.
    pub fn tokens(accounts: Accounts, auth: AuthService) -> Self {
        Self::new(accounts, Logins::Tokens(Box::new(auth)))
    }

    fn new(accounts: Accounts, logins: Logins) -> Self {
        Self {
            accounts,
            logins,
            after_provider: "/".to_string(),
            allowed_origins: Vec::new(),
            proxies: 0,
        }
    }

    /// Reads the address of users from `X-Forwarded-For`, as in
    /// [`client_ip`](crate::client_ip). **Needed behind a reverse proxy**, or all
    /// users share the same limits. Leave it off without one.
    pub fn behind_proxy(self) -> Self {
        self.behind_proxies(1)
    }

    /// Like [`behind_proxy`](Self::behind_proxy), behind more than one. For example 2 if
    /// Cloudflare is in front of the proxy of your host. Count exactly, as
    /// [`client_ip_behind`] explains.
    pub fn behind_proxies(mut self, proxies: usize) -> Self {
        self.proxies = proxies;
        self
    }

    /// Other websites that may use the cookies, such as `https://app.example.com` for a
    /// frontend with its own address. They need CORS too, for example from `actix-cors`.
    pub fn allowed_origins<T: Into<String>>(
        mut self,
        origins: impl IntoIterator<Item = T>,
    ) -> Self {
        self.allowed_origins = origins.into_iter().map(Into::into).collect();
        self
    }

    /// The page that users come back to after a [provider](crate::AccountsBuilder::with_providers), with
    /// cookies. `/` by default. What happened is added to it, such as
    /// `/#status=logged_in`.
    ///
    /// # Panics
    /// If it contains a `#`, or is neither a path nor an address with `https://` or
    /// `http://`.
    pub fn after_provider(mut self, page: &str) -> Self {
        let path = page.starts_with('/') && !page.starts_with("//");
        let address = page.starts_with("https://") || page.starts_with("http://");
        assert!(
            (path || address) && !page.contains('#'),
            "after_provider: `{page}` must be a path or an address, without `#`"
        );
        self.after_provider = page.to_string();
        self
    }

    /// Middleware for your own routes, which lets only users in who are logged in here.
    /// They find out who it is with [`CurrentUser`](crate::CurrentUser).
    ///
    /// Users get a 403 while they still have to do something, in this order:
    ///
    /// 1. `email_not_verified`, unless
    ///    [`verified_email_only`](crate::AccountsConfig::verified_email_only) is off.
    /// 2. `two_factor_needed`, if their role
    ///    [requires it](crate::AccountsBuilder::require_two_factor_for).
    /// 3. `profile_needed`, if your [`UserData`](crate::UserData) requires something.
    pub fn login_required(&self) -> LoginRequired {
        LoginRequired::new(self)
    }

    /// The routes, for `configure`. Put them in a scope such as `/auth`.
    pub fn routes(&self) -> impl FnOnce(&mut web::ServiceConfig) + use<> {
        let auth = self.clone();
        move |cfg| {
            let accounts = auth.accounts.clone();
            let mut routes = Routes {
                auth: web::Data::new(auth),
                cfg,
            };
            login::routes(&mut routes);
            account::routes(&mut routes);
            if accounts.sends_emails() {
                email::routes(&mut routes);
            }
            if accounts.two_factor.is_some() {
                two_factor::routes(&mut routes);
            }
            if accounts.providers.is_some() {
                providers::routes(&mut routes);
            }
        }
    }

    pub(super) fn cross_origin(&self) -> CrossOriginProtection {
        CrossOriginProtection::new(self.allowed_origins.iter().cloned())
    }

    /// The address to count requests by.
    pub(super) fn ip(&self, req: &HttpRequest) -> Option<IpAddr> {
        static WARNING: Once = Once::new();
        if self.proxies == 0 && req.headers().contains_key("X-Forwarded-For") {
            WARNING.call_once(|| {
                tracing::warn!(
                    "a request has the header X-Forwarded-For. If this app is behind a proxy, \
                     call AuthRoutes::behind_proxy, or all users share the same limits"
                );
            });
        }
        client_ip_behind(req, self.proxies)
    }
}

/// Adds routes, all with the same protection.
pub(super) struct Routes<'a> {
    pub auth: web::Data<AuthRoutes>,
    cfg: &'a mut web::ServiceConfig,
}

impl Routes<'_> {
    /// For everyone, but not from other websites if there are cookies.
    pub fn open(&mut self, path: &str, route: Route) {
        self.add(path, route, Access::open(&self.auth));
    }

    /// For users who are logged in, also before they verify their email.
    pub fn logged_in(&mut self, path: &str, route: Route) {
        let login = self.auth.login_required().allow_unverified();
        self.add(path, route, Access::Login(login));
    }

    /// For users who are logged in, and have verified their email if they must. They may
    /// need these routes for what they still have to do.
    pub fn verified(&mut self, path: &str, route: Route) {
        let login = self.auth.login_required().allow_incomplete();
        self.add(path, route, Access::Login(login));
    }

    fn add(&mut self, path: &str, route: Route, access: Access) {
        let resource = web::resource(path)
            .app_data(self.auth.clone())
            .app_data(answers::json_config())
            .route(route)
            .wrap(access)
            // Many of the answers contain secrets.
            .wrap(DefaultHeaders::new().add(("Cache-Control", "no-store")));
        self.cfg.service(resource);
    }
}
