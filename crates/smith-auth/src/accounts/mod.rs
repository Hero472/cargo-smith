//! Registration, login and logout.

#[allow(clippy::module_inception)]
pub mod accounts;
pub mod config;
pub mod cookie;
mod email;
pub mod limiter;
pub mod mailer;
pub mod registration;
mod sessions;
mod tokens;
mod validation;

pub use accounts::Accounts;

#[cfg(test)]
pub(crate) mod test_utils {
    use super::Accounts;
    use crate::{MemorySessions, MemoryUsers, NewUser, Registration, UserRecord};

    pub const PASSWORD: &str = "correct horse";

    pub fn accounts() -> Accounts {
        Accounts::new(MemoryUsers::default(), MemorySessions::default())
    }

    pub fn registration(username: &str, password: &str) -> Registration {
        Registration {
            username: username.into(),
            email: Some(format!("{}@example.com", username.trim())),
            password: password.into(),
        }
    }

    /// A stored user without the cost of hashing a password.
    pub async fn stored_user(accounts: &Accounts) -> UserRecord {
        let user = NewUser {
            username: "ana".into(),
            email: None,
            email_verified_at: None,
            password_hash: None,
            role: "user".into(),
        };
        accounts.inner.users.create(user).await.unwrap()
    }
}
