//! The second step of a login, and turning it on and off.

use actix_web::http::StatusCode;
use actix_web::{HttpRequest, HttpResponse, web};
use serde::Deserialize;
use serde_json::json;

use super::answers::{Answer, done};
use super::routes::{AuthRoutes, Routes};
use crate::CurrentUser;

pub(super) fn routes(routes: &mut Routes<'_>) {
    routes.open("/login/code", web::post().to(finish_login));
    routes.verified("/two-factor/start", web::post().to(start));
    routes.verified("/two-factor/confirm", web::post().to(confirm));
    routes.verified("/two-factor/disable", web::post().to(disable));
}

#[derive(Deserialize)]
struct LoginCodeForm {
    token: String,
    code: String,
}

async fn finish_login(
    auth: web::Data<AuthRoutes>,
    form: web::Json<LoginCodeForm>,
    req: HttpRequest,
) -> Answer {
    let ip = auth.ip(&req);
    let user = auth.accounts.finish_login(&form.token, &form.code, ip);
    auth.log_in(&user.await?, StatusCode::OK).await
}

#[derive(Deserialize)]
struct StartForm {
    password: Option<String>,
}

/// The page draws the address as a QR code. The secret is for typing it in instead.
async fn start(
    auth: web::Data<AuthRoutes>,
    user: CurrentUser,
    form: web::Json<StartForm>,
) -> Answer {
    let url = auth
        .accounts
        .start_two_factor(&user, form.password.as_deref())
        .await?;
    let secret = url
        .split(['?', '&'])
        .find_map(|p| p.strip_prefix("secret="));
    Ok(HttpResponse::Ok().json(json!({ "url": url, "secret": secret })))
}

#[derive(Deserialize)]
struct ConfirmForm {
    code: String,
}

async fn confirm(
    auth: web::Data<AuthRoutes>,
    user: CurrentUser,
    form: web::Json<ConfirmForm>,
) -> Answer {
    let codes = auth.accounts.confirm_two_factor(&user, &form.code).await?;
    Ok(HttpResponse::Ok().json(json!({ "recovery_codes": codes })))
}

#[derive(Deserialize)]
struct DisableForm {
    password: Option<String>,
    code: String,
}

async fn disable(
    auth: web::Data<AuthRoutes>,
    user: CurrentUser,
    form: web::Json<DisableForm>,
) -> Answer {
    auth.accounts
        .disable_two_factor(&user, form.password.as_deref(), &form.code)
        .await?;
    done()
}
