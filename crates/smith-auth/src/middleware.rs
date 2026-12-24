use std::future::{Ready, ready};
use std::pin::Pin;

use actix_web::{
    Error, HttpMessage,
    body::{EitherBody, MessageBody},
    dev::{Service, ServiceRequest, ServiceResponse, Transform, forward_ready},
    http::header,
};

use crate::{AuthError, AuthService, Claims};

/// Actix Web middleware that requires a valid access token.
///
/// Reads `Authorization: Bearer <token>`, or `?token=` on WebSocket upgrades
/// (browsers cannot set headers there). On success the [`Claims`] are stored in
/// the request extensions, where the role guards read them.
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

impl<S, B> Transform<S, ServiceRequest> for JwtMiddleware
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error>,
    S::Future: 'static,
    B: MessageBody + 'static,
{
    type Response = ServiceResponse<EitherBody<B>>;
    type Error = Error;
    type Transform = JwtMiddlewareService<S>;
    type InitError = ();
    type Future = Ready<Result<Self::Transform, Self::InitError>>;

    fn new_transform(&self, service: S) -> Self::Future {
        ready(Ok(JwtMiddlewareService {
            service,
            auth: self.auth.clone(),
        }))
    }
}

/// Per-request service that performs JWT validation.
pub struct JwtMiddlewareService<S> {
    service: S,
    auth: AuthService,
}

impl<S, B> Service<ServiceRequest> for JwtMiddlewareService<S>
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error>,
    S::Future: 'static,
    B: MessageBody + 'static,
{
    type Response = ServiceResponse<EitherBody<B>>;
    type Error = Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>>>>;

    forward_ready!(service);

    fn call(&self, req: ServiceRequest) -> Self::Future {
        match authenticate(&self.auth, &req) {
            Ok(claims) => {
                req.extensions_mut().insert(claims);
                let response = self.service.call(req);
                Box::pin(async move { Ok(response.await?.map_into_left_body()) })
            }
            // A response rather than an error, so outer middleware (CORS) still applies.
            Err(err) => {
                let response = req.error_response(err).map_into_right_body();
                Box::pin(ready(Ok(response)))
            }
        }
    }
}

fn authenticate(auth: &AuthService, req: &ServiceRequest) -> Result<Claims, AuthError> {
    let token = bearer_token(req)
        .or_else(|| websocket_token(req))
        .ok_or(AuthError::Unauthorized("missing token"))?;
    auth.verify_access_token(&token)
}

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
    use crate::{DefaultRoles, RequireAdmin, generate_secret};
    use actix_web::{App, http::StatusCode, test, web};

    /// Sends one request to an admin-only route behind the middleware.
    async fn status(auth: &AuthService, req: test::TestRequest) -> StatusCode {
        let app = test::init_service(
            App::new().service(
                web::scope("")
                    .wrap(JwtMiddleware::new(auth.clone()))
                    .route("/admin", web::get().to(|_: RequireAdmin| async { "ok" })),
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
        let admin = auth.token_pair("1", "ana", &DefaultRoles::Admin).unwrap();
        let user = auth.token_pair("2", "bob", &DefaultRoles::User).unwrap();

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
        let pair = auth.token_pair("1", "ana", &DefaultRoles::Admin).unwrap();
        let uri = format!("/admin?token={}", pair.access_token);

        let plain = test::TestRequest::with_uri(&uri);
        assert_eq!(status(&auth, plain).await, StatusCode::UNAUTHORIZED);
        let upgrade = test::TestRequest::with_uri(&uri).insert_header(("Upgrade", "websocket"));
        assert_eq!(status(&auth, upgrade).await, StatusCode::OK);
    }
}
