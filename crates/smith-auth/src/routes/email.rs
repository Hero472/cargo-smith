//! Verifying an email, and resetting a forgotten password.

use actix_web::{HttpRequest, web};
use serde::Deserialize;

use super::answers::{Answer, done};
use super::routes::{AuthRoutes, Routes};
use crate::{AuthError, CurrentUser};

pub(super) fn routes(routes: &mut Routes<'_>) {
    routes.open("/verify", web::post().to(verify));
    if routes.auth.accounts.verified_email_required() {
        // Nobody is logged in before.
        routes.open("/verify/code", web::post().to(verify_code));
        routes.open("/verify/resend", web::post().to(resend));
    } else {
        routes.logged_in("/verify/code", web::post().to(verify_own_code));
        routes.logged_in("/verify/resend", web::post().to(resend_own));
    }
    routes.open("/password/forgot", web::post().to(forgot_password));
    routes.open("/password/reset", web::post().to(reset_password));
    routes.open("/invitation", web::post().to(accept_invitation));
}

#[derive(Deserialize)]
struct LinkForm {
    token: String,
    password: String,
}

/// With the link, which may be opened on another device.
async fn verify(
    auth: web::Data<AuthRoutes>,
    form: web::Json<LinkForm>,
    req: HttpRequest,
) -> Answer {
    let ip = auth.ip(&req);
    let verified = auth.accounts.verify_email(&form.token, &form.password, ip);
    verified.await?;
    done()
}

#[derive(Deserialize)]
struct OwnCodeForm {
    code: String,
}

async fn verify_own_code(
    auth: web::Data<AuthRoutes>,
    user: CurrentUser,
    form: web::Json<OwnCodeForm>,
) -> Answer {
    auth.accounts.verify_own_email(&user, &form.code).await?;
    done()
}

async fn resend_own(auth: web::Data<AuthRoutes>, user: CurrentUser) -> Answer {
    let (user, _) = auth.accounts.current_login(&user).await?;
    if !user.email_unverified() {
        return Err(AuthError::Invalid("your email is verified already"));
    }
    auth.accounts.send_verification(&user.id).await?;
    done()
}

#[derive(Deserialize)]
struct CodeForm {
    email: String,
    code: String,
    password: String,
}

async fn verify_code(
    auth: web::Data<AuthRoutes>,
    form: web::Json<CodeForm>,
    req: HttpRequest,
) -> Answer {
    let ip = auth.ip(&req);
    let accounts = &auth.accounts;
    let verified = accounts.verify_email_code(&form.email, &form.code, &form.password, ip);
    verified.await?;
    done()
}

#[derive(Deserialize)]
struct EmailForm {
    email: String,
}

/// The same answer whether or not the email has an account.
async fn resend(
    auth: web::Data<AuthRoutes>,
    form: web::Json<EmailForm>,
    req: HttpRequest,
) -> Answer {
    let ip = auth.ip(&req);
    auth.accounts.resend_verification(&form.email, ip).await?;
    done()
}

/// The same answer whether or not the email has an account.
async fn forgot_password(
    auth: web::Data<AuthRoutes>,
    form: web::Json<EmailForm>,
    req: HttpRequest,
) -> Answer {
    let ip = auth.ip(&req);
    let accounts = &auth.accounts;
    accounts.request_password_reset(&form.email, ip).await?;
    done()
}

#[derive(Deserialize)]
struct ResetForm {
    token: String,
    new_password: String,
}

/// They have to log in after it, also with their code if they use one.
async fn reset_password(auth: web::Data<AuthRoutes>, form: web::Json<ResetForm>) -> Answer {
    let accounts = &auth.accounts;
    accounts
        .reset_password(&form.token, &form.new_password)
        .await?;
    done()
}

/// The first password of someone who was invited. They have to log in after it.
async fn accept_invitation(auth: web::Data<AuthRoutes>, form: web::Json<LinkForm>) -> Answer {
    let accounts = &auth.accounts;
    accounts
        .accept_invitation(&form.token, &form.password)
        .await?;
    done()
}
