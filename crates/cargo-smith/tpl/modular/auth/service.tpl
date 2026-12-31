use std::io;

use cargo_smith::{
    Accounts, AccountsConfig, AppError, AppMailer, Config, Db, MongoSessions, MongoUsers,
    MongoVerifications, Role,
};

use super::mailer::mailer;
use crate::server::config;

/// Opens the stored users and logins.
pub async fn accounts(db: &Db, mailer: AppMailer) -> Result<Accounts, AppError> {
    let settings = AccountsConfig {
        username_required: Config::get_or("USERNAME_REQUIRED", "true") == "true",
        verified_email_required: Config::get_or("VERIFIED_EMAIL_REQUIRED", "true") == "true",
        ..Default::default()
    };
    let accounts = Accounts::builder(MongoUsers::new(db).await?, MongoSessions::new(db).await?)
        .with_config(settings)
        .with_email(MongoVerifications::new(db).await?, mailer)
        .with_roles(super::roles::ROLES)
        .build()?;
    Ok(accounts)
}

/// Gives an existing user all the power. Register first, then run on the server:
/// `cargo run -- make-admin ana`
pub async fn make_admin(name: &str) -> io::Result<()> {
    let db = config::database().await?;
    let mailer = mailer().map_err(io::Error::other)?;
    let accounts = accounts(&db, mailer).await.map_err(io::Error::other)?;
    let user = accounts.find_user(name).await.map_err(io::Error::other)?;
    let user = user.ok_or_else(|| io::Error::other("no such user, register first"))?;
    let system = accounts.as_system();
    system
        .change_role(&user.id, Role::SUPER_ADMIN)
        .await
        .map_err(io::Error::other)?;
    println!("{name} is a super admin now");
    Ok(())
}
