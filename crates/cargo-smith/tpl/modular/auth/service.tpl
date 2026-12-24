use cargo_smith::{
    Accounts, AccountsConfig, AppError, AuthError, Config, Db, DefaultRoles, MongoSessions, MongoUsers,
    MongoVerifications, Registration,
};

use super::mailer::ConsoleMailer;

/// Opens the stored users and logins, and creates the first admin.
pub async fn accounts(db: &Db) -> Result<Accounts, AppError> {
    let config = AccountsConfig {
        verified_email_required: Config::get_or("VERIFIED_EMAIL_REQUIRED", "true") == "true",
        ..Default::default()
    };
    let accounts = Accounts::with_config(
        MongoUsers::new(db).await?,
        MongoSessions::new(db).await?,
        config,
    )
    .with_email(MongoVerifications::new(db).await?, ConsoleMailer);
    create_admin(&accounts).await?;
    Ok(accounts)
}

async fn create_admin(accounts: &Accounts) -> Result<(), AppError> {
    let username = Config::get_or("ADMIN_USERNAME", "");
    let password = Config::get_or("ADMIN_PASSWORD", "");
    if username.is_empty()
        || password.is_empty()
        || accounts.find_user(&username).await?.is_some()
    {
        return Ok(());
    }
    let admin = Registration {
        username,
        email: Some(Config::get_or("ADMIN_EMAIL", "")).filter(|email| !email.is_empty()),
        password,
    };
    let created = accounts
        .create_user(admin, &DefaultRoles::Admin)
        .await;
    match created {
        // Another server instance may have created it in the meantime.
        Ok(_) | Err(AuthError::UsernameTaken) => Ok(()),
        Err(err) => Err(err.into()),
    }
}
