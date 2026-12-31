//! Registration, login and logout.

#[allow(clippy::module_inception)]
pub mod accounts;
pub mod acting_as;
pub mod as_system;
mod builder;
pub mod config;
pub mod cookie;
mod email;
pub mod events;
pub(crate) mod identity;
mod invitations;
pub mod limiter;
pub mod logged_in;
mod login;
pub mod mailer;
mod messages;
pub(crate) mod open_login;
mod password_reset;
mod passwords;
pub mod registration;
mod remove_user;
mod roles;
mod sessions;
pub mod times;
pub mod token_data;
mod tokens;
pub mod user_data;
mod usernames;
mod validation;

pub use accounts::Accounts;
pub use builder::AccountsBuilder;

#[cfg(test)]
pub(crate) mod test_utils {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime};

    use actix_web::rt;
    use async_trait::async_trait;

    use super::mailer::{Email, MailError, Mailer, Message};
    use super::{Accounts, AccountsBuilder};
    use crate::common::lock;
    use crate::{
        CurrentUser, MemorySessions, MemoryUsers, NewUser, Registration, Role, StoreError,
        UserChange, UserRecord, UserStore,
    };

    pub const PASSWORD: &str = "correct horse";
    /// The email of `registration("ana", ...)`.
    pub const EMAIL: &str = "ana@example.com";

    /// Keeps the emails instead of sending them. All must be for Ana, except invitations.
    #[derive(Clone, Default)]
    pub struct Inbox(Arc<Mutex<Vec<Email>>>);

    #[async_trait]
    impl Mailer for Inbox {
        async fn send(&self, email: Email) -> Result<(), MailError> {
            lock(&self.0).push(email);
            Ok(())
        }
    }

    impl Inbox {
        /// Waits for the message number `count`, which is sent in the background.
        pub async fn wait_for(&self, count: usize) -> Email {
            for _ in 0..1000 {
                if let Some(email) = lock(&self.0).get(count - 1) {
                    if !matches!(email.message, Message::Invited { .. }) {
                        assert_eq!(
                            (&*email.to, email.username.as_deref()),
                            (EMAIL, Some("ana"))
                        );
                    }
                    return email.clone();
                }
                rt::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("message {count} did not arrive");
        }

        /// The token and code of a message to verify an email.
        pub async fn secrets(&self, count: usize) -> (String, String) {
            match self.wait_for(count).await.message {
                Message::VerifyEmail { token, code } => (token, code),
                _ => panic!("message {count} does not verify an email"),
            }
        }

        pub fn count(&self) -> usize {
            lock(&self.0).len()
        }
    }

    /// Users who registered `age` ago. While it is `broken`, passwords cannot be changed and
    /// users not deleted, to see what is left when something stops halfway.
    #[derive(Default)]
    pub struct TestUsers {
        pub users: MemoryUsers,
        pub broken: AtomicBool,
        pub age: Duration,
    }

    impl TestUsers {
        fn check(&self) -> Result<(), StoreError> {
            match self.broken.load(Ordering::Relaxed) {
                true => Err(StoreError::Other("the database is down".into())),
                false => Ok(()),
            }
        }

        fn older(&self, mut user: UserRecord) -> UserRecord {
            user.created_at -= self.age;
            user
        }
    }

    #[async_trait]
    impl UserStore for Arc<TestUsers> {
        async fn find_by_id(&self, id: &str) -> Result<Option<UserRecord>, StoreError> {
            let user = self.users.find_by_id(id).await?;
            Ok(user.map(|user| self.older(user)))
        }

        async fn find_by_username(&self, name: &str) -> Result<Option<UserRecord>, StoreError> {
            let user = self.users.find_by_username(name).await?;
            Ok(user.map(|user| self.older(user)))
        }

        async fn find_by_email(&self, email: &str) -> Result<Option<UserRecord>, StoreError> {
            let user = self.users.find_by_email(email).await?;
            Ok(user.map(|user| self.older(user)))
        }

        async fn find_by_role(&self, role: &str) -> Result<Vec<UserRecord>, StoreError> {
            self.users.find_by_role(role).await
        }

        async fn create(&self, user: NewUser) -> Result<UserRecord, StoreError> {
            Ok(self.older(self.users.create(user).await?))
        }

        async fn update(&self, id: &str, change: UserChange) -> Result<bool, StoreError> {
            if matches!(change, UserChange::Password(_)) {
                self.check()?;
            }
            self.users.update(id, change).await
        }

        async fn delete(&self, id: &str) -> Result<bool, StoreError> {
            self.check()?;
            self.users.delete(id).await
        }
    }

    pub fn accounts() -> Accounts {
        builder().build().unwrap()
    }

    /// To turn on more than [`accounts`] has.
    pub fn builder() -> AccountsBuilder {
        Accounts::builder(MemoryUsers::default(), MemorySessions::default())
    }

    /// The same users and logins, as before the app sent emails.
    pub fn without_email(accounts: &Accounts) -> Accounts {
        Accounts {
            email: None,
            ..accounts.clone()
        }
    }

    pub fn registration(username: &str, password: &str) -> Registration {
        Registration {
            username: Some(username.into()),
            email: Some(format!("{}@example.com", username.trim())),
            password: password.into(),
            profile: None,
        }
    }

    pub fn without_username(name: &str) -> Registration {
        Registration {
            username: None,
            ..registration(name, PASSWORD)
        }
    }

    /// Logs a user in with a cookie session.
    pub async fn session(accounts: &Accounts, user: &UserRecord) -> CurrentUser {
        let ttl = Duration::from_secs(60 * 60);
        let cookie = accounts
            .start_session(&user.logged_in(), ttl)
            .await
            .unwrap();
        accounts.session_user(&cookie).await.unwrap().unwrap()
    }

    /// As if they had used the link in the email.
    pub async fn verify(accounts: &Accounts, user: &UserRecord) {
        let change = UserChange::VerifyEmail {
            address: user.email.clone().unwrap(),
            at: SystemTime::now(),
        };
        assert!(accounts.inner.users.update(&user.id, change).await.unwrap());
    }

    /// A stored user without the cost of hashing a password.
    pub async fn stored_user(accounts: &Accounts) -> UserRecord {
        user_with_role(accounts, "ana", Role::USER).await
    }

    /// Like [`stored_user`], with another name and role.
    pub async fn user_with_role(accounts: &Accounts, name: &str, role: Role) -> UserRecord {
        let user = NewUser {
            username: Some(name.into()),
            email: None,
            email_verified_at: None,
            password_hash: None,
            role: role.as_str().into(),
        };
        accounts.inner.users.create(user).await.unwrap()
    }
}
