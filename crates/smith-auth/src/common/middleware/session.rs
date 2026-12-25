use std::rc::Rc;

use actix_web::{HttpMessage, dev::ServiceRequest};

use super::gate::{Gate, impl_gate_middleware};
use crate::{Accounts, AuthError, SessionConfig};

/// Actix Web middleware that requires a valid session cookie.
///
/// Looks the session and its user up on every request, so logging out and role
/// changes take effect at once. On success the
/// [`CurrentUser`](crate::CurrentUser) is stored for handlers.
///
/// Browsers attach cookies to requests from other sites too, so wrap the whole
/// app in [`CrossOriginProtection`](crate::CrossOriginProtection) as well.
#[derive(Clone)]
pub struct SessionMiddleware {
    accounts: Accounts,
    config: Rc<SessionConfig>,
}

impl SessionMiddleware {
    pub fn new(accounts: Accounts, config: SessionConfig) -> Self {
        Self {
            accounts,
            config: Rc::new(config),
        }
    }
}

impl Gate for SessionMiddleware {
    async fn check(&self, req: &ServiceRequest) -> Result<(), AuthError> {
        const REJECTED: AuthError = AuthError::Unauthorized("not logged in");

        let cookie = req.cookie(&self.config.cookie_name).ok_or(REJECTED)?;
        let user = self.accounts.session_user(cookie.value()).await?;
        req.extensions_mut().insert(user.ok_or(REJECTED)?);
        Ok(())
    }
}

impl_gate_middleware!(SessionMiddleware);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::test_utils::{accounts, stored_user};
    use crate::{CurrentUser, Permission};
    use actix_web::{App, web};

    #[actix_web::test]
    async fn requires_a_valid_cookie_until_logout() {
        let accounts = accounts();
        let user = stored_user(&accounts).await;
        let config = SessionConfig::default();
        let token = accounts.start_session(&user, config.ttl).await.unwrap();

        let app = actix_web::test::init_service(
            App::new().service(
                web::scope("")
                    .wrap(SessionMiddleware::new(accounts.clone(), config.clone()))
                    .route(
                        "/me",
                        web::get().to(|user: CurrentUser| async move { user.id }),
                    )
                    .route(
                        "/admin",
                        web::get().to(|user: CurrentUser| async move {
                            user.require(Permission::VIEW_USERS).map(|()| "ok")
                        }),
                    ),
            ),
        )
        .await;
        let get = async |path: &str, cookie: Option<&str>| {
            let mut req = actix_web::test::TestRequest::with_uri(path);
            if let Some(token) = cookie {
                req = req.cookie(config.cookie(token.to_string()));
            }
            let response = actix_web::test::call_service(&app, req.to_request()).await;
            response.status().as_u16()
        };

        assert_eq!(get("/me", None).await, 401);
        assert_eq!(get("/me", Some("forged")).await, 401);
        assert_eq!(get("/me", Some(&token)).await, 200);
        assert_eq!(get("/admin", Some(&token)).await, 403);
        accounts.logout_everywhere(&user.id).await.unwrap();
        assert_eq!(get("/me", Some(&token)).await, 401);
    }
}
