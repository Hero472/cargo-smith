use cargo_smith::{
    Accounts, AccountsConfig, AppError, Config, Db, MongoSessions, MongoUsers,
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
    .with_email(MongoVerifications::new(db).await?, ConsoleMailer)
    .with_roles(super::roles::ROLES);
    create_admin(&accounts).await?;
    Ok(accounts)
}

/// Does nothing if there is a super admin already, whatever their name is.
async fn create_admin(accounts: &Accounts) -> Result<(), AppError> {
    let setting = |key| Some(Config::get_or(key, "")).filter(|value| !value.is_empty());
    let (username, email) = (setting("ADMIN_USERNAME"), setting("ADMIN_EMAIL"));
    if let Some(password) = setting("ADMIN_PASSWORD")
        && (username.is_some() || email.is_some())
    {
        let admin = Registration { username, email, password };
        accounts.create_first_admin(admin).await?;
    }
    Ok(())
}
