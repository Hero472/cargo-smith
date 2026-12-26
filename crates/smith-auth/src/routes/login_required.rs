use actix_web::{HttpMessage, dev::ServiceRequest};

use super::routes::{AuthRoutes, Logins};
use crate::common::middleware::gate::{Gate, impl_gate_middleware};
use crate::{AuthError, CrossOriginProtection, CurrentUser, JwtMiddleware, SessionMiddleware};

/// Middleware from [`AuthRoutes::login_required`].
///
/// With [`RequirePermission`](crate::RequirePermission), wrap this one *after* it.
#[derive(Clone)]
pub struct LoginRequired {
    login: LoginCheck,
    verified_only: bool,
}

#[derive(Clone)]
enum LoginCheck {
    Cookies(CrossOriginProtection, SessionMiddleware),
    Tokens(Box<JwtMiddleware>),
}

impl LoginRequired {
    pub(super) fn new(auth: &AuthRoutes) -> Self {
        let login = match &auth.logins {
            Logins::Cookies(config) => LoginCheck::Cookies(
                auth.cross_origin(),
                SessionMiddleware::new(auth.accounts.clone(), config.clone()),
            ),
            Logins::Tokens(tokens) => {
                LoginCheck::Tokens(Box::new(JwtMiddleware::new(tokens.as_ref().clone())))
            }
        };
        Self {
            login,
            verified_only: auth.accounts.verified_email_only(),
        }
    }

    /// Also lets users in who have not verified their email, for example to delete their
    /// account.
    pub fn allow_unverified(mut self) -> Self {
        self.verified_only = false;
        self
    }
}

impl Gate for LoginRequired {
    async fn check(&self, req: &ServiceRequest) -> Result<(), AuthError> {
        match &self.login {
            LoginCheck::Cookies(cross_origin, session) => {
                cross_origin.check(req).await?;
                session.check(req).await?;
            }
            LoginCheck::Tokens(tokens) => tokens.check(req).await?,
        }
        match req.extensions().get::<CurrentUser>() {
            Some(user) if self.verified_only => user.require_verified_email(),
            Some(_) => Ok(()),
            None => Err(AuthError::Unauthorized("not logged in")),
        }
    }
}

impl_gate_middleware!(LoginRequired);

/// Who may use one of the ready-made routes.
#[derive(Clone)]
pub(super) enum Access {
    Everyone,
    SameOrigin(CrossOriginProtection),
    Login(LoginRequired),
}

impl Access {
    pub fn open(auth: &AuthRoutes) -> Self {
        match auth.logins {
            // Otherwise another website could log a user in to the account of an attacker.
            Logins::Cookies(_) => Self::SameOrigin(auth.cross_origin()),
            Logins::Tokens(_) => Self::Everyone,
        }
    }
}

impl Gate for Access {
    async fn check(&self, req: &ServiceRequest) -> Result<(), AuthError> {
        match self {
            Self::Everyone => Ok(()),
            Self::SameOrigin(cross_origin) => cross_origin.check(req).await,
            Self::Login(login) => login.check(req).await,
        }
    }
}

impl_gate_middleware!(Access);
