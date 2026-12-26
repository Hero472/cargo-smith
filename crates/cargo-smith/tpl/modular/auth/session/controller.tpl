use std::net::IpAddr;

use actix_web::{HttpRequest, HttpResponse, Responder, web};
use cargo_smith::{
    Accounts, ApiResponse, AppError, Config, CurrentUser, Registration, SessionConfig,
    ValidatedJson, client_ip,
};

use super::model::{ChangePassword, LoginRequest, RegisterRequest, EmailRequest, ResetPassword, VerifyEmailRequest};

/// The client's address, to limit repeated requests.
fn ip(req: &HttpRequest) -> Option<IpAddr> {
    client_ip(req, Config::get_or("BEHIND_PROXY", "false") == "true")
}

/// The answer is the same if the email already has an account. Its owner gets an
/// email about it.
pub async fn register(
    req: HttpRequest,
    accounts: web::Data<Accounts>,
    body: ValidatedJson<RegisterRequest>,
) -> Result<impl Responder, AppError> {
    let body = body.into_inner();
    let registration = Registration {
        username: body.username,
        email: Some(body.email),
        password: body.password,
        ..Default::default()
    };
    accounts.register(registration, ip(&req)).await?;
    Ok(ApiResponse::created("registered, check your email", ()))
}

/// The answer is the same whether or not the email belongs to an account.
pub async fn resend_verification(
    req: HttpRequest,
    accounts: web::Data<Accounts>,
    body: ValidatedJson<EmailRequest>,
) -> Result<impl Responder, AppError> {
    accounts.resend_verification(&body.into_inner().email, ip(&req)).await?;
    Ok(ApiResponse::<()>::success(
        "if this email needs to be verified, a message is on its way",
    ))
}

pub async fn verify_email(
    req: HttpRequest,
    accounts: web::Data<Accounts>,
    body: web::Json<VerifyEmailRequest>,
) -> Result<impl Responder, AppError> {
    match body.into_inner() {
        VerifyEmailRequest::Link { token, password } => {
            accounts.verify_email(&token, &password, ip(&req)).await?
        }
        VerifyEmailRequest::Code { email, code, password } => {
            accounts.verify_email_code(&email, &code, &password, ip(&req)).await?
        }
    }
    Ok(ApiResponse::<()>::success("email verified"))
}

/// The answer is the same whether or not the email belongs to an account.
pub async fn forgot_password(
    req: HttpRequest,
    accounts: web::Data<Accounts>,
    body: ValidatedJson<EmailRequest>,
) -> Result<impl Responder, AppError> {
    accounts.request_password_reset(&body.into_inner().email, ip(&req)).await?;
    Ok(ApiResponse::<()>::success(
        "if this email has an account, a message is on its way",
    ))
}

/// Logs the user out everywhere, so they have to log in with the new password.
pub async fn reset_password(
    accounts: web::Data<Accounts>,
    body: ValidatedJson<ResetPassword>,
) -> Result<impl Responder, AppError> {
    let ResetPassword { token, new_password } = body.into_inner();
    accounts.reset_password(&token, &new_password).await?;
    Ok(ApiResponse::<()>::success("password changed, log in again"))
}

pub async fn login(
    req: HttpRequest,
    accounts: web::Data<Accounts>,
    session: web::Data<SessionConfig>,
    body: ValidatedJson<LoginRequest>,
) -> Result<impl Responder, AppError> {
    let LoginRequest { username, password } = body.into_inner();
    // With `with_two_factor`, handle `Login::CodeNeeded` here instead of `into_user`.
    let user = accounts.login(&username, &password, ip(&req)).await?.into_user()?;
    let token = accounts.start_session(&user, session.ttl).await?;
    Ok(HttpResponse::Ok()
        .cookie(session.cookie(token))
        .json(ApiResponse::ok("login successful", accounts.current_user(&user))))
}

pub async fn me(user: CurrentUser) -> impl Responder {
    ApiResponse::ok("current user", user)
}

/// Logs the user out everywhere, so they have to log in again.
pub async fn change_password(
    user: CurrentUser,
    accounts: web::Data<Accounts>,
    session: web::Data<SessionConfig>,
    body: ValidatedJson<ChangePassword>,
) -> Result<impl Responder, AppError> {
    let body = body.into_inner();
    accounts
        .change_password(&user.id, &body.current_password, &body.new_password)
        .await?;
    Ok(logged_out(&session))
}

pub async fn logout(
    user: CurrentUser,
    accounts: web::Data<Accounts>,
    session: web::Data<SessionConfig>,
) -> Result<impl Responder, AppError> {
    accounts.logout(&user).await?;
    Ok(logged_out(&session))
}

pub async fn logout_all(
    user: CurrentUser,
    accounts: web::Data<Accounts>,
    session: web::Data<SessionConfig>,
) -> Result<impl Responder, AppError> {
    accounts.logout_everywhere(&user.id).await?;
    Ok(logged_out(&session))
}

fn logged_out(session: &SessionConfig) -> HttpResponse {
    HttpResponse::NoContent()
        .cookie(session.removal_cookie())
        .finish()
}
