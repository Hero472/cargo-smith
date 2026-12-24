use cargo_smith::{AppError, AuthService, Config, DefaultRoles, TokenPair};

use super::model::{Account, LoginRequest};

pub async fn login(auth: &AuthService, request: LoginRequest) -> Result<TokenPair, AppError> {
    let account = find_account(&request.username, &request.password)
        .await?
        .ok_or(AppError::Unauthorized("invalid username or password"))?;
    Ok(auth.token_pair(&account.id, &account.username, &account.role)?)
}

/// Returns the account matching the credentials.
///
/// TODO: replace this development account with a lookup in your database. Store
/// passwords with `AuthService::hash_password` and compare them with
/// `AuthService::verify_password`.
async fn find_account(username: &str, password: &str) -> Result<Option<Account>, AppError> {
    let expected_password = Config::get_or("DEV_PASSWORD", "");
    let matches = !expected_password.is_empty()
        && username == Config::get_or("DEV_USERNAME", "admin")
        && password == expected_password;

    Ok(matches.then(|| Account {
        id: "dev".to_string(),
        username: username.to_string(),
        role: DefaultRoles::Admin,
    }))
}
