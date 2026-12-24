use actix_web::{Responder, web};
use cargo_smith::{ApiResponse, AppError, AuthService, ValidatedJson};

use super::model::{LoginRequest, RefreshRequest};
use super::service;

pub async fn login(
    auth: web::Data<AuthService>,
    body: ValidatedJson<LoginRequest>,
) -> Result<impl Responder, AppError> {
    let tokens = service::login(&auth, body.into_inner()).await?;
    Ok(ApiResponse::ok("login successful", tokens))
}

pub async fn refresh(
    auth: web::Data<AuthService>,
    body: ValidatedJson<RefreshRequest>,
) -> Result<impl Responder, AppError> {
    let tokens = auth.refresh(&body.into_inner().refresh_token)?;
    Ok(ApiResponse::ok("token refreshed", tokens))
}
