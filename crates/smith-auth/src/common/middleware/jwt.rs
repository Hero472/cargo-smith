use actix_web::{HttpMessage, dev::ServiceRequest, http::header};

use super::gate::{Gate, impl_gate_middleware};
use crate::{AuthError, AuthService, Claims, CurrentUser};

/// Actix Web middleware that requires a valid access token.
///
/// Reads `Authorization: Bearer <token>`, or `?token=` on WebSocket upgrades
/// (browsers cannot set headers there). On success the [`CurrentUser`] is stored in
/// the request extensions, where handlers read it, along with the raw [`Claims`].
///
/// Wrap only the scope that needs protection, so routes such as login and CORS
/// preflight requests stay reachable.
#[derive(Clone)]
pub struct JwtMiddleware {
    auth: AuthService,
}

impl JwtMiddleware {
    pub fn new(auth: AuthService) -> Self {
        Self { auth }
    }
}

impl Gate for JwtMiddleware {
    async fn check(&self, req: &ServiceRequest) -> Result<(), AuthError> {
        let token = bearer_token(req)
            .or_else(|| websocket_token(req))
            .ok_or(AuthError::Unauthorized("missing token"))?;
        let claims: Claims = self.auth.verify_access_token(&token)?;

        let mut extensions = req.extensions_mut();
        extensions.insert(CurrentUser::from(claims.clone()));
        extensions.insert(claims);
        Ok(())
    }
}

impl_gate_middleware!(JwtMiddleware);

fn bearer_token(req: &ServiceRequest) -> Option<String> {
    let value = req.headers().get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then(|| token.trim().to_string())
}

fn websocket_token(req: &ServiceRequest) -> Option<String> {
    let upgrade = req.headers().get(header::UPGRADE)?.to_str().ok()?;
    if !upgrade.eq_ignore_ascii_case("websocket") {
        return None;
    }
    url::form_urlencoded::parse(req.query_string().as_bytes())
        .find(|(key, value)| key == "token" && !value.is_empty())
        .map(|(_, value)| value.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Permission, RequirePermission, Role, generate_secret};
    use actix_web::{App, http::StatusCode, test, web};

    /// Sends one request to an admin-only route behind the middleware.
    async fn status(auth: &AuthService, req: test::TestRequest) -> StatusCode {
        let app = test::init_service(
            App::new().service(
                web::scope("")
                    .wrap(RequirePermission::new(Permission::VIEW_USERS))
                    .wrap(JwtMiddleware::new(auth.clone()))
                    .route("/admin", web::get().to(async || "ok")),
            ),
        )
        .await;
        test::call_service(&app, req.to_request()).await.status()
    }

    fn bearer(token: &str) -> test::TestRequest {
        test::TestRequest::with_uri("/admin")
            .insert_header(("Authorization", format!("Bearer {token}")))
    }

    #[actix_web::test]
    async fn checks_token_and_role() {
        let auth = AuthService::new(generate_secret()).unwrap();
        let admin = auth.stateless_token_pair("1", "ana", Role::ADMIN).unwrap();
        let user = auth.stateless_token_pair("2", "bob", Role::USER).unwrap();

        assert_eq!(
            status(&auth, bearer(&admin.access_token)).await,
            StatusCode::OK
        );
        assert_eq!(
            status(&auth, bearer(&user.access_token)).await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            status(&auth, bearer(&admin.refresh_token)).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            status(&auth, test::TestRequest::with_uri("/admin")).await,
            StatusCode::UNAUTHORIZED
        );
    }

    #[actix_web::test]
    async fn query_token_only_works_for_websockets() {
        let auth = AuthService::new(generate_secret()).unwrap();
        let pair = auth.stateless_token_pair("1", "ana", Role::ADMIN).unwrap();
        let uri = format!("/admin?token={}", pair.access_token);

        let plain = test::TestRequest::with_uri(&uri);
        assert_eq!(status(&auth, plain).await, StatusCode::UNAUTHORIZED);
        let upgrade = test::TestRequest::with_uri(&uri).insert_header(("Upgrade", "websocket"));
        assert_eq!(status(&auth, upgrade).await, StatusCode::OK);
    }
}
