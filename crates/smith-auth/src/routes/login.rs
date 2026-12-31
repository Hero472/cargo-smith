//! Registering, logging in and out.

use actix_web::http::StatusCode;
use actix_web::{HttpRequest, HttpResponse, web};
use serde::Deserialize;
use serde_json::json;

use super::answers::{Answer, done};
use super::routes::{AuthRoutes, Logins, Routes};
use crate::{AuthError, CurrentUser, LoggedIn, Registration};

pub(super) fn routes(routes: &mut Routes<'_>) {
    if routes.auth.accounts.registration_open() {
        routes.open("/register", web::post().to(register));
    }
    routes.open("/login", web::post().to(login));
    routes.logged_in("/logout", web::post().to(logout));
    routes.logged_in("/logout-everywhere", web::post().to(logout_everywhere));
    if matches!(routes.auth.logins, Logins::Tokens(_)) {
        routes.open("/refresh", web::post().to(refresh));
    }
}

async fn register(
    auth: web::Data<AuthRoutes>,
    form: web::Json<Registration>,
    req: HttpRequest,
) -> Answer {
    let accounts = &auth.accounts;
    let user = accounts.register(form.into_inner(), auth.ip(&req)).await?;
    match user {
        Some(user) if !(accounts.verified_email_required() && user.email_unverified()) => {
            auth.log_in(&LoggedIn::new(user), StatusCode::CREATED).await
        }
        // The same answer if the email was taken.
        _ => Ok(HttpResponse::Ok().json(json!({ "status": "check_your_email" }))),
    }
}

#[derive(Deserialize)]
struct LoginForm {
    /// The username or the email.
    #[serde(alias = "email", alias = "username")]
    login: String,
    password: String,
}

async fn login(
    auth: web::Data<AuthRoutes>,
    form: web::Json<LoginForm>,
    req: HttpRequest,
) -> Answer {
    let ip = auth.ip(&req);
    let login = auth.accounts.login(&form.login, &form.password, ip).await?;
    auth.continue_login(login).await
}

async fn logout(auth: web::Data<AuthRoutes>, user: CurrentUser) -> Answer {
    auth.accounts.logout(&user).await?;
    logged_out(&auth)
}

async fn logout_everywhere(auth: web::Data<AuthRoutes>, user: CurrentUser) -> Answer {
    auth.accounts.logout_everywhere(&user.id).await?;
    logged_out(&auth)
}

fn logged_out(auth: &AuthRoutes) -> Answer {
    match &auth.logins {
        Logins::Cookies(config) => Ok(HttpResponse::NoContent()
            .cookie(config.removal_cookie())
            .finish()),
        Logins::Tokens(_) => done(),
    }
}

#[derive(Deserialize)]
struct RefreshForm {
    refresh_token: String,
}

async fn refresh(auth: web::Data<AuthRoutes>, form: web::Json<RefreshForm>) -> Answer {
    let Logins::Tokens(tokens) = &auth.logins else {
        return Err(AuthError::NotFound("there are no tokens"));
    };
    let refreshed = auth.accounts.refresh_tokens(tokens, &form.refresh_token);
    Ok(HttpResponse::Ok().json(refreshed.await?))
}
