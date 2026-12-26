use std::net::IpAddr;

use actix_web::{HttpRequest, Responder, web};
use cargo_smith::{
    Accounts, ApiResponse, AppError, AuthService, Config, CurrentUser, Registration, ValidatedJson,
    client_ip,
};

use super::model::{ChangePassword, LoginRequest, RefreshRequest, RegisterRequest, EmailRequest, ResetPassword, VerifyEmailRequest};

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
    auth: web::Data<AuthService>,
    body: ValidatedJson<LoginRequest>,
) -> Result<impl Responder, AppError> {
    let LoginRequest { username, password } = body.into_inner();
    // With `with_two_factor`, handle `Login::CodeNeeded` here instead of `into_user`.
    let user = accounts.login(&username, &password, ip(&req)).await?.into_user()?;
    let tokens = accounts.issue_tokens(&auth, &user).await?;
    Ok(ApiResponse::ok("login successful", tokens))
}

/// Each refresh token works once. Clients must store the new one they receive.
pub async fn refresh(
    accounts: web::Data<Accounts>,
    auth: web::Data<AuthService>,
    body: ValidatedJson<RefreshRequest>,
) -> Result<impl Responder, AppError> {
    let token = body.into_inner().refresh_token;
    let tokens = accounts.refresh_tokens(&auth, &token).await?;
    Ok(ApiResponse::ok("token refreshed", tokens))
}

pub async fn me(user: CurrentUser) -> impl Responder {
    ApiResponse::ok("current user", user)
}

/// Logs the user out everywhere, so clients have to log in again.
pub async fn change_password(
    user: CurrentUser,
    accounts: web::Data<Accounts>,
    body: ValidatedJson<ChangePassword>,
) -> Result<impl Responder, AppError> {
    let body = body.into_inner();
    accounts
        .change_password(&user.id, &body.current_password, &body.new_password)
        .await?;
    Ok(ApiResponse::<()>::no_content())
}

/// Stops the refresh token. The access token expires by itself within 15 minutes.
pub async fn logout(
    user: CurrentUser,
    accounts: web::Data<Accounts>,
) -> Result<impl Responder, AppError> {
    accounts.logout(&user).await?;
    Ok(ApiResponse::<()>::no_content())
}

pub async fn logout_all(
    user: CurrentUser,
    accounts: web::Data<Accounts>,
) -> Result<impl Responder, AppError> {
    accounts.logout_everywhere(&user.id).await?;
    Ok(ApiResponse::<()>::no_content())
}
