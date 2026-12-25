use serde::Deserialize;
use validator::Validate;

// `cargo_smith::Accounts` checks new usernames, emails and passwords.

#[derive(Deserialize, Validate)]
pub struct RegisterRequest {
    /// Optional with `USERNAME_REQUIRED=false`.
    #[validate(length(min = 1))]
    pub username: Option<String>,
    #[validate(email)]
    pub email: String,
    #[validate(length(min = 1))]
    pub password: String,
}

#[derive(Deserialize, Validate)]
pub struct LoginRequest {
    /// The username or the email.
    #[serde(alias = "email")]
    #[validate(length(min = 1))]
    pub username: String,
    #[validate(length(min = 1))]
    pub password: String,
}

#[derive(Deserialize, Validate)]
pub struct ChangePassword {
    #[validate(length(min = 1))]
    pub current_password: String,
    #[validate(length(min = 1))]
    pub new_password: String,
}

#[derive(Deserialize, Validate)]
pub struct EmailRequest {
    #[validate(length(min = 1))]
    pub email: String,
}

#[derive(Deserialize, Validate)]
pub struct ResetPassword {
    #[validate(length(min = 1))]
    pub token: String,
    #[validate(length(min = 1))]
    pub new_password: String,
}

/// Either the token from the link, or the email and the code. The password proves
/// that whoever received the email is also who registered.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum VerifyEmailRequest {
    Link { token: String, password: String },
    Code { email: String, code: String, password: String },
}
