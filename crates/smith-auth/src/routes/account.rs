//! What users change about themselves.

use actix_web::http::StatusCode;
use actix_web::{HttpResponse, web};
use serde::Deserialize;
use serde_json::Value;

use super::answers::Answer;
use super::routes::{AuthRoutes, Routes};
use crate::{AuthError, CurrentUser, UserRecord};

pub(super) fn routes(routes: &mut Routes<'_>) {
    routes.logged_in("/me", web::get().to(me));
    if routes.auth.accounts.has_profiles() {
        routes.verified("/profile", web::post().to(create_profile));
    }
    routes.verified("/username", web::put().to(change_username));
    routes.verified("/password", web::put().to(change_password));
}

/// As they are in the database now, also if a token says something older.
async fn me(auth: web::Data<AuthRoutes>, user: CurrentUser) -> Answer {
    let (user, _) = auth.accounts.current_login(&user).await?;
    Ok(HttpResponse::Ok().json(auth.describe(&user).await?))
}

/// For users who registered without one, for example with Google.
async fn create_profile(
    auth: web::Data<AuthRoutes>,
    user: CurrentUser,
    form: web::Json<Value>,
) -> Answer {
    auth.accounts.create_profile(&user, &form).await?;
    let user = find(&auth, &user).await?;
    Ok(HttpResponse::Ok().json(auth.describe(&user).await?))
}

#[derive(Deserialize)]
struct UsernameForm {
    username: String,
}

async fn change_username(
    auth: web::Data<AuthRoutes>,
    user: CurrentUser,
    form: web::Json<UsernameForm>,
) -> Answer {
    auth.accounts.open_login(&user).await?;
    let changed = auth
        .accounts
        .change_username(&user.id, Some(&form.username));
    changed.await?;
    let user = find(&auth, &user).await?;
    Ok(HttpResponse::Ok().json(auth.describe(&user).await?))
}

#[derive(Deserialize)]
struct PasswordForm {
    current_password: String,
    new_password: String,
}

/// Ends all logins, and starts a new one for this device.
async fn change_password(
    auth: web::Data<AuthRoutes>,
    user: CurrentUser,
    form: web::Json<PasswordForm>,
) -> Answer {
    auth.accounts.open_login(&user).await?;
    let (current, new) = (&form.current_password, &form.new_password);
    let changed = auth.accounts.change_password(&user.id, current, new);
    changed.await?;
    auth.log_in(&find(&auth, &user).await?, StatusCode::OK)
        .await
}

async fn find(auth: &AuthRoutes, user: &CurrentUser) -> Result<UserRecord, AuthError> {
    let found = auth.accounts.find_user_by_id(&user.id).await?;
    found.ok_or(AuthError::Unauthorized("user no longer exists"))
}
