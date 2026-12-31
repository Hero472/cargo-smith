use std::rc::Rc;

use actix_web::{HttpMessage, dev::ServiceRequest};

use super::gate::{Gate, RenewedCookie, impl_gate_middleware};
use crate::{Accounts, AuthError, SessionConfig};

/// Actix Web middleware that requires a valid session cookie.
///
/// Looks the session and its user up on every request, so logging out and role
/// changes take effect at once. Logins that are used do not expire: the session and its
/// cookie are renewed, at most once a day. On success the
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
        let user = self.accounts.use_session(cookie.value(), self.config.ttl);
        let (user, renewed) = user.await?.ok_or(REJECTED)?;
        if renewed {
            let cookie = self.config.cookie(cookie.value().to_string());
            req.extensions_mut().insert(RenewedCookie(cookie));
        }
        req.extensions_mut().insert(user);
        Ok(())
    }
}

impl_gate_middleware!(SessionMiddleware);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::test_utils::{accounts, stored_user};
    use crate::{CurrentUser, Permission};
    use actix_web::{App, HttpResponse, web};

    #[actix_web::test]
    async fn renews_the_cookie_of_users_who_come_back() {
        let accounts = accounts();
        let user = stored_user(&accounts).await;
        let config = SessionConfig::default();
        let logged_out = config.removal_cookie();
        let app = actix_web::test::init_service(
            App::new()
                .wrap(SessionMiddleware::new(accounts.clone(), config.clone()))
                .route("/me", web::get().to(HttpResponse::Ok))
                .route(
                    "/logout",
                    web::get().to(move || {
                        let cookie = logged_out.clone();
                        async move { HttpResponse::Ok().cookie(cookie).finish() }
                    }),
                ),
        )
        .await;
        let cookies = async |path: &str, token: &str| {
            let req = actix_web::test::TestRequest::with_uri(path)
                .cookie(config.cookie(token.to_string()))
                .to_request();
            let response = actix_web::test::call_service(&app, req).await;
            assert_eq!(response.status(), 200);
            let cookies = response.response().cookies();
            cookies
                .map(|cookie| cookie.value().to_string())
                .collect::<Vec<_>>()
        };

        let new = accounts
            .start_session(&user.logged_in(), config.ttl)
            .await
            .unwrap();
        assert!(cookies("/me", &new).await.is_empty());

        // As if they had logged in two days ago
        let day = std::time::Duration::from_secs(24 * 60 * 60);
        for (path, expected) in [("/me", "old"), ("/logout", "")] {
            let created_at = std::time::SystemTime::now() - day * 2;
            let session = crate::Session {
                id: crate::AuthService::hash("old"),
                user_id: user.id.clone(),
                refresh_id: None,
                previous_refresh_id: None,
                rotated_at: None,
                created_at,
                expires_at: created_at + config.ttl,
            };
            accounts.store_session(session).await.unwrap();
            assert_eq!(cookies(path, "old").await, [expected]);
            assert!(cookies("/me", "old").await.is_empty(), "renewed already");
        }
    }

    #[actix_web::test]
    async fn requires_a_valid_cookie_until_logout() {
        let accounts = accounts();
        let user = stored_user(&accounts).await;
        let config = SessionConfig::default();
        let token = accounts
            .start_session(&user.logged_in(), config.ttl)
            .await
            .unwrap();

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
