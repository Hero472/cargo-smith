//! Logging in with a password.

use std::net::IpAddr;

use crate::accounts::validation;
use crate::{Accounts, AuthError, Login};

impl Accounts {
    /// Checks a username or email, and a password.
    ///
    /// The user is logged in with [`Login::Done`]. With [`Login::CodeNeeded`], they have
    /// turned on [two-factor login](crate::AccountsBuilder::with_two_factor), and have to type a code first.
    ///
    /// Pass the client's address, for example from [`client_ip`](crate::client_ip),
    /// to limit failures per address. **Without it, anyone can lock a user out** by
    /// failing on purpose.
    ///
    /// # Errors
    /// [`AuthError::Unauthorized`] if they are wrong or the email still has to be
    /// verified, without saying which, [`AuthError::TooManyAttempts`] after repeated
    /// failures, [`AuthError::Blocked`] if they are right but the user is blocked, and
    /// [`AuthError::Invalid`] for a username if
    /// [`login_with_email_only`](crate::AccountsConfig::login_with_email_only) is set.
    pub async fn login(
        &self,
        name: &str,
        password: &str,
        ip: Option<IpAddr>,
    ) -> Result<Login, AuthError> {
        let verified_only = self.inner.config.verified_email_required;
        // Someone who registers a taken email and then logs in must get the same
        // answer as if it had been free.
        let rejected = || {
            AuthError::Unauthorized(if verified_only {
                "invalid credentials, or the email is not verified yet"
            } else {
                "invalid credentials"
            })
        };

        let name = validation::normalize(name);
        // Usernames cannot contain an `@`.
        if self.inner.config.login_with_email_only && !name.contains('@') {
            return Err(AuthError::Invalid("log in with your email"));
        }
        // Such an account cannot exist, and must not fill the limiter's memory.
        if !validation::is_username(&name) && validation::check_email(&name).is_err() {
            return Err(rejected());
        }
        // Counted by what was typed. A shared count for the username and the email
        // would tell that they belong to the same user.
        self.inner.limiter.attempt(&name, ip)?;

        let user = self.find_user(&name).await?;
        let hash = user.as_ref().and_then(|user| user.password_hash.as_deref());
        let matches = self.inner.passwords.verify(password, hash).await?;
        let user = user
            .filter(|_| matches)
            .filter(|user| !(verified_only && user.email_unverified()))
            .ok_or_else(rejected)?;
        self.inner.limiter.succeeded(&name, ip);
        // The user may type the other one next time.
        for name in user.username.iter().chain(&user.email) {
            self.inner.limiter.remember(name, ip);
        }

        // Only someone who knows the password may learn this.
        if user.is_blocked() {
            return Err(AuthError::Blocked);
        }
        self.ask_for_code(user).await
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::accounts::test_utils::{
        PASSWORD, accounts, builder, registration, session, stored_user,
    };
    use crate::{AccountsConfig, AuthService, LoginLimits, generate_secret};

    #[actix_web::test]
    async fn registers_and_logs_in() {
        let accounts = accounts();
        let user = accounts
            .register(registration(" Ana ", PASSWORD), None)
            .await;
        let user = user.unwrap().unwrap();
        assert_eq!(
            (user.username.as_deref(), &*user.role),
            (Some("ana"), "user")
        );
        assert_eq!(user.email.as_deref(), Some("ana@example.com"));
        assert!(user.email_verified_at.is_none());

        for name in ["aNa", "ANA@example.com"] {
            assert!(accounts.login(name, PASSWORD, None).await.is_ok(), "{name}");
        }
        for (name, password) in [("ana", "wrong"), ("nobody", PASSWORD), ("", "")] {
            assert!(matches!(
                accounts.login(name, password, None).await,
                Err(AuthError::Unauthorized("invalid credentials"))
            ));
        }
    }

    #[actix_web::test]
    async fn users_without_a_password_cannot_use_one() {
        let accounts = accounts();
        let user = stored_user(&accounts).await;
        let ana = session(&accounts, &user).await;
        for password in ["", PASSWORD] {
            assert!(accounts.login("ana", password, None).await.is_err());
            let change = accounts.change_password(&ana, password, PASSWORD);
            assert!(matches!(change.await, Err(AuthError::Forbidden(_))));
        }
    }

    #[actix_web::test]
    async fn blocked_users_are_out_until_unblocked() {
        let accounts = accounts();
        let auth = AuthService::new(generate_secret()).unwrap();
        let user = accounts.register(registration("ana", PASSWORD), None).await;
        let user = user.unwrap().unwrap();
        let ttl = Duration::from_secs(60);
        let cookie = accounts
            .start_session(&user.logged_in(), ttl)
            .await
            .unwrap();
        let tokens = accounts
            .issue_tokens(&auth, &user.logged_in())
            .await
            .unwrap();

        assert!(
            accounts
                .as_system()
                .block(&user.id, None, Some("spam"))
                .await
                .unwrap()
        );
        assert!(accounts.session_user(&cookie).await.unwrap().is_none());
        let refreshed = accounts.refresh_tokens(&auth, &tokens.refresh_token).await;
        assert!(refreshed.is_err());
        assert!(matches!(
            accounts.login("ana", PASSWORD, None).await,
            Err(AuthError::Blocked)
        ));
        // A stranger does not learn that the user is blocked.
        assert!(matches!(
            accounts.login("ana", "wrong", None).await,
            Err(AuthError::Unauthorized(_))
        ));
        // Not even logins that were created at the same moment work.
        let cookie = accounts
            .start_session(&user.logged_in(), ttl)
            .await
            .unwrap();
        assert!(accounts.session_user(&cookie).await.unwrap().is_none());
        let tokens = accounts
            .issue_tokens(&auth, &user.logged_in())
            .await
            .unwrap();
        assert!(matches!(
            accounts.refresh_tokens(&auth, &tokens.refresh_token).await,
            Err(AuthError::Blocked)
        ));

        assert!(accounts.as_system().unblock(&user.id).await.unwrap());
        assert!(accounts.login("ana", PASSWORD, None).await.is_ok());
        assert!(
            !accounts
                .as_system()
                .block("nobody", None, None)
                .await
                .unwrap()
        );
    }

    #[actix_web::test]
    async fn blocks_can_end_by_themselves() {
        let accounts = accounts();
        let user = stored_user(&accounts).await;
        let blocked = async |until| {
            accounts
                .as_system()
                .block(&user.id, Some(until), None)
                .await
                .unwrap();
            let user = accounts.find_user("ana").await.unwrap().unwrap();
            user.is_blocked()
        };
        let minute = Duration::from_secs(60);
        assert!(blocked(SystemTime::now() + minute).await);
        assert!(!blocked(SystemTime::now() - minute).await);
    }

    #[actix_web::test]
    async fn limits_failed_logins() {
        let config = AccountsConfig {
            login_limits: LoginLimits {
                per_account_and_ip: 1,
                ..Default::default()
            },
            ..Default::default()
        };
        let accounts = builder().with_config(config).build().unwrap();
        assert!(accounts.login("ana", "wrong", None).await.is_err());
        assert!(matches!(
            accounts.login("ana", "wrong", None).await,
            Err(AuthError::TooManyAttempts { .. })
        ));
    }

    #[actix_web::test]
    async fn strangers_cannot_lock_a_user_out() {
        let config = AccountsConfig {
            login_limits: LoginLimits {
                per_account_and_ip: 1,
                per_account: 3,
                ..Default::default()
            },
            ..Default::default()
        };
        let accounts = builder().with_config(config).build().unwrap();
        let ana = registration("ana", PASSWORD);
        accounts.register(ana, None).await.unwrap();
        let ip = |last| Some(IpAddr::from([1, 2, 3, last]));
        let limited = async |name, last| {
            let result = accounts.login(name, "wrong", ip(last)).await;
            matches!(result, Err(AuthError::TooManyAttempts { .. }))
        };

        // Ana logs in at home with her username.
        assert!(accounts.login("ana", PASSWORD, ip(100)).await.is_ok());
        // One stranger, then many
        assert!(!limited("ana@example.com", 1).await);
        assert!(limited("ana@example.com", 1).await);
        assert!(!limited("ana@example.com", 2).await);
        assert!(!limited("ana@example.com", 3).await);
        assert!(limited("ana@example.com", 4).await);
        // At home she can still log in, also with her email.
        let login = accounts.login("ana@example.com", PASSWORD, ip(100));
        assert!(login.await.is_ok());
    }
}
