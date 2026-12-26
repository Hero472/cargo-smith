//! What the routes answer.

use actix_web::error::InternalError;
use actix_web::http::StatusCode;
use actix_web::{HttpResponse, ResponseError, web};
use serde_json::{Value, json};

use super::routes::{AuthRoutes, Logins};
use crate::{AuthError, Login, UserRecord};

pub(super) type Answer = Result<HttpResponse, AuthError>;

pub(super) fn done() -> Answer {
    Ok(HttpResponse::NoContent().finish())
}

/// Answers a body that is not as expected like every other error.
pub(super) fn json_config() -> web::JsonConfig {
    web::JsonConfig::default().error_handler(|err, _| {
        let message = json!({ "message": err.to_string(), "code": "invalid" });
        let response = HttpResponse::build(err.status_code()).json(message);
        InternalError::from_response(err, response).into()
    })
}

impl AuthRoutes {
    /// Logs a user in, unless they need a code first.
    pub(super) async fn continue_login(&self, login: Login) -> Answer {
        match login {
            Login::Done(user) => self.log_in(&user, StatusCode::OK).await,
            Login::CodeNeeded(token) => {
                Ok(HttpResponse::Ok().json(json!({ "status": "code_needed", "token": token })))
            }
        }
    }

    /// Only for users who have shown who they are.
    pub(super) async fn log_in(&self, user: &UserRecord, status: StatusCode) -> Answer {
        let mut body = json!({ "status": "logged_in", "user": self.describe(user).await? });
        let mut response = HttpResponse::build(status);
        match &self.logins {
            Logins::Cookies(config) => {
                let token = self.accounts.start_session(user, config.ttl).await?;
                response.cookie(config.cookie(token));
            }
            Logins::Tokens(tokens) => {
                let pair = self.accounts.issue_tokens(tokens, user).await?;
                body["access_token"] = pair.access_token.into();
                body["refresh_token"] = pair.refresh_token.into();
            }
        }
        Ok(response.json(body))
    }

    /// What users see of themselves, enough for a settings page.
    pub(super) async fn describe(&self, user: &UserRecord) -> Result<Value, AuthError> {
        let accounts = &self.accounts;
        let current = accounts.login_user(user).await?;
        let next_step = self.login_required().check_user(&current).err();
        let mut answer = json!({
            "id": user.id,
            "username": user.username,
            "email": user.email,
            "email_verified": user.email_verified_at.is_some(),
            "has_password": user.password_hash.is_some(),
            "role": user.role,
            "permissions": current.permissions,
            // The error that your own routes would answer with.
            "next_step": next_step.map(|err| err.code()),
        });
        if accounts.two_factor.is_some() {
            answer["two_factor"] = accounts.has_two_factor(&user.id).await?.into();
        }
        if accounts.providers.is_some() {
            let connected = accounts.connected_providers(&user.id).await?;
            let names = connected.into_iter().map(|kind| kind.as_str());
            answer["providers"] = names.collect();
        }
        if accounts.has_profiles() {
            answer["profile"] = accounts.load_profile(user).await?.into();
        }
        Ok(answer)
    }
}
