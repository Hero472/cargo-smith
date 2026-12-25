use cargo_smith::{
    Accounts, AccountsConfig, AppError, AuthError, Config, Db, DefaultRoles, MongoSessions, MongoUsers,
    MongoVerifications, Registration,
};

use super::mailer::ConsoleMailer;

/// Opens the stored users and logins, and creates the first admin.
pub async fn accounts(db: &Db) -> Result<Accounts, AppError> {
    let config = AccountsConfig {
        username_required: Config::get_or("USERNAME_REQUIRED", "true") == "true",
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
    let setting = |key| Some(Config::get_or(key, "")).filter(|value| !value.is_empty());
    let (username, email) = (setting("ADMIN_USERNAME"), setting("ADMIN_EMAIL"));
    let (Some(name), Some(password)) = (username.as_ref().or(email.as_ref()), setting("ADMIN_PASSWORD"))
    else {
        return Ok(());
    };
    if accounts.find_user(name).await?.is_some() {
        return Ok(());
    }
    let by_email = username.is_none();
    let admin = Registration {
        username,
        email,
        password,
    };
    let created = accounts
        .create_user(admin, &DefaultRoles::Admin)
        .await;
    match created {
        // Another server instance may have created it in the meantime.
        Ok(_) | Err(AuthError::UsernameTaken) => Ok(()),
        Err(AuthError::EmailTaken) if by_email => Ok(()),
        Err(err) => Err(err.into()),
    }
}
