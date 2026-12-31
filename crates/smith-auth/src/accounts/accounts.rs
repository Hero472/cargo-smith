use std::net::IpAddr;
use std::sync::Arc;
use std::time::SystemTime;

use serde_json::Value;

use super::builder::AccountsBuilder;
use super::config::AccountsConfig;
use super::events::{Event, Events};
use super::limiter::{Limiter, LoginLimiter};
use super::messages::EmailSender;
use super::registration::Registration;
use super::times::Times;
use super::token_data::LoadJson;
use super::user_data::JsonProfiles;
use super::validation;
use crate::auth::password::Passwords;
use crate::providers::ProviderSettings;
use crate::roles::RoleSet;
use crate::stores::{NewUser, SessionStore, StoreError, UserChange, UserRecord, UserStore};
use crate::teams::TeamSettings;
use crate::two_factor::TwoFactorSettings;
use crate::{AuthError, CurrentUser, Login, Role};

/// Registration, login and logout, on top of a [`UserStore`] and a [`SessionStore`].
///
/// After [`login`](Self::login), either issue JWTs with
/// [`issue_tokens`](Self::issue_tokens) or start a cookie session with
/// [`start_session`](Self::start_session). Both can be ended early.
///
/// Usernames and emails are case-insensitive and stored in lowercase. Cloning is cheap.
#[derive(Clone)]
pub struct Accounts {
    pub(super) inner: Arc<Inner>,
    pub(super) email: Option<Arc<EmailSender>>,
    pub(super) token_data: Option<Arc<dyn LoadJson>>,
    pub(super) user_data: Option<Arc<dyn JsonProfiles>>,
    pub(super) events: Option<Arc<dyn Events>>,
    pub(crate) roles: RoleSet,
    pub(crate) teams: Option<Arc<TeamSettings>>,
    pub(crate) providers: Option<Arc<ProviderSettings>>,
    pub(crate) two_factor: Option<Arc<TwoFactorSettings>>,
    /// Roles that cannot do anything without two-factor login.
    pub(crate) two_factor_roles: Vec<&'static str>,
}

pub(super) struct Inner {
    pub(super) users: Box<dyn UserStore>,
    pub(super) sessions: Box<dyn SessionStore>,
    pub(super) config: AccountsConfig,
    pub(super) limiter: LoginLimiter,
    pub(super) passwords: Passwords,
    requests: Limiter,
}

impl Inner {
    pub(super) fn new(
        users: Box<dyn UserStore>,
        sessions: Box<dyn SessionStore>,
        config: AccountsConfig,
    ) -> Self {
        Self {
            users,
            sessions,
            limiter: LoginLimiter::new(config.login_limits),
            passwords: Passwords::new(config.passwords_at_once),
            requests: Limiter::new(config.request_limits.window),
            config,
        }
    }
}

impl Accounts {
    /// Starts setting up the accounts of an app, with the stores that every app needs. Turn
    /// on the rest, and then call [`build`](AccountsBuilder::build).
    pub fn builder(users: impl UserStore, sessions: impl SessionStore) -> AccountsBuilder {
        AccountsBuilder::new(users, sessions)
    }

    /// Whether everyone needs an email: also to see if it is of an allowed domain.
    pub(crate) fn email_required(&self) -> bool {
        let config = &self.inner.config;
        config.email_required || !config.allowed_email_domains.is_empty()
    }

    pub(crate) fn times(&self) -> &Times {
        &self.inner.config.times
    }

    pub(crate) fn registration_open(&self) -> bool {
        self.inner.config.registration_open
    }

    /// Whether a new user may come in by themselves.
    pub(crate) fn check_may_register(&self, email: Option<&str>) -> Result<(), AuthError> {
        if !self.registration_open() {
            return Err(AuthError::RegistrationClosed);
        }
        if email.is_some_and(|email| !self.inner.config.allows_email(email)) {
            return Err(AuthError::EmailNotAllowed);
        }
        Ok(())
    }

    pub(crate) fn verified_email_required(&self) -> bool {
        self.inner.config.verified_email_required
    }

    pub(crate) fn sends_emails(&self) -> bool {
        self.email.is_some()
    }

    /// Whether users can do nothing before they verify their email.
    pub(crate) fn verified_email_only(&self) -> bool {
        let config = &self.inner.config;
        let only = config.verified_email_only || !config.allowed_email_domains.is_empty();
        only && self.email.is_some()
    }

    pub(crate) fn login_limiter(&self) -> &LoginLimiter {
        &self.inner.limiter
    }

    pub(crate) fn admins_enter_teams(&self) -> bool {
        self.inner.config.admins_enter_teams
    }

    /// Registers a user with [`Role::USER`], and saves their profile if you have
    /// [`UserData`](crate::UserData). Call it from a request handler.
    ///
    /// After [`with_email`](crate::AccountsBuilder::with_email), it also sends the message to verify
    /// the email, without waiting for it.
    ///
    /// If [`verified_email_required`](AccountsConfig::verified_email_required) is
    /// set too, an email that is taken is not an error. The result is `None`, and the
    /// owner of the email is told instead. **Answer the same in both cases**, or
    /// strangers can find out who has an account. For the same reason the profile is saved
    /// in the background then. If that fails it is logged, and the user is asked again
    /// after they log in.
    ///
    /// Pass the client's address, as in [`login`](Self::login), to limit
    /// registrations.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] or [`AuthError::PasswordTooShort`] if something is not
    /// acceptable, [`AuthError::UsernameTaken`], [`AuthError::EmailTaken`] unless it
    /// is hidden as described, and [`AuthError::TooManyAttempts`]. Also
    /// [`AuthError::RegistrationClosed`] and [`AuthError::EmailNotAllowed`] if the
    /// [`AccountsConfig`] says so, and what your
    /// [`UserData`](crate::UserData) returns.
    pub async fn register(
        &self,
        registration: Registration,
        ip: Option<IpAddr>,
    ) -> Result<Option<UserRecord>, AuthError> {
        if !self.registration_open() {
            return Err(AuthError::RegistrationClosed);
        }
        if self.inner.config.username_required && registration.username.is_none() {
            return Err(AuthError::Invalid("username is required"));
        }
        if self.email_required() && registration.email.is_none() {
            return Err(AuthError::Invalid("email is required"));
        }
        let mut registration = self.validate(registration)?;
        self.check_may_register(registration.email.as_deref())?;
        if let Some(username) = &registration.username {
            validation::check_reserved(username, &self.inner.config)?;
        }
        let mut profile = registration.profile.take();
        if let Some(profiles) = &self.user_data {
            if profile.is_none() && profiles.required() {
                // Its message names what is missing.
                profile = Some(serde_json::json!({}));
            }
            profile.iter().try_for_each(|form| profiles.read(form))?;
        }
        self.limit_requests(ip)?;
        // Before looking at the email, so the answer never depends on it.
        self.check_profile(profile.as_ref()).await?;
        // Checked first, so the answer for a taken username never depends on the email.
        if let Some(username) = &registration.username
            && self.inner.users.find_by_username(username).await?.is_some()
        {
            return Err(AuthError::UsernameTaken);
        }

        let email = registration.email.clone();
        let hide_taken = self.inner.config.verified_email_required && self.email.is_some();
        match (self.store(registration, Role::USER).await, email) {
            (Err(AuthError::EmailTaken), Some(email)) if hide_taken => {
                self.tell_owner_in_background(email);
                Ok(None)
            }
            (Ok(user), Some(_)) if hide_taken => {
                self.finish_registration_in_background(user.clone(), profile);
                Ok(Some(user))
            }
            (Ok(user), email) => {
                self.save_profile_or_undo(&user, profile.as_ref()).await?;
                if email.is_some() && self.email.is_some() {
                    self.verify_in_background(user.clone());
                }
                self.tell(Event::Registered(user.clone())).await;
                Ok(Some(user))
            }
            (Err(err), _) => Err(err),
        }
    }

    /// Whether the app accepts a profile that has the right fields.
    pub(super) async fn check_profile(&self, form: Option<&Value>) -> Result<(), AuthError> {
        match (&self.user_data, form) {
            (Some(profiles), Some(form)) => profiles.check(form).await,
            _ => Ok(()),
        }
    }

    pub(super) async fn save_profile(
        &self,
        user: &UserRecord,
        form: Option<&Value>,
    ) -> Result<(), AuthError> {
        match (&self.user_data, form) {
            (Some(profiles), Some(form)) => profiles.save(user, form).await,
            _ => Ok(()),
        }
    }

    /// Saves the profile of a new user, or removes them again.
    pub(super) async fn save_profile_or_undo(
        &self,
        user: &UserRecord,
        form: Option<&Value>,
    ) -> Result<(), AuthError> {
        let saved = self.save_profile(user, form).await;
        if saved.is_err() {
            self.remove_user(&user.id).await?;
        }
        saved
    }

    /// Counts a request that anyone can make, without being logged in.
    pub(crate) fn limit_requests(&self, ip: Option<IpAddr>) -> Result<(), AuthError> {
        let limit = self.inner.config.request_limits.per_ip;
        self.inner.requests.attempt_ip(ip, limit)
    }

    pub(super) fn validate(&self, registration: Registration) -> Result<Registration, AuthError> {
        let username = registration.username.as_deref();
        let username = username.map(validation::normalize);
        let email = registration.email.as_deref().map(validation::normalize);
        if username.is_none() && email.is_none() {
            return Err(AuthError::Invalid("username or email is required"));
        }
        if let Some(username) = &username {
            validation::check_username(username, &self.inner.config)?;
        }
        if let Some(email) = &email {
            validation::check_email(email)?;
        }
        let min_length = self.inner.config.min_password_length;
        validation::check_password(&registration.password, min_length)?;
        Ok(Registration {
            username,
            email,
            password: registration.password,
            profile: registration.profile,
        })
    }

    pub(super) async fn store(
        &self,
        valid: Registration,
        role: Role,
    ) -> Result<UserRecord, AuthError> {
        let user = NewUser {
            username: valid.username,
            email: valid.email,
            email_verified_at: None,
            password_hash: Some(self.inner.passwords.hash(&valid.password).await?),
            role: role.as_str().to_string(),
        };
        self.inner.users.create(user).await.map_err(|e| match e {
            StoreError::DuplicateUsername => AuthError::UsernameTaken,
            StoreError::DuplicateEmail => AuthError::EmailTaken,
            other => other.into(),
        })
    }

    /// An email in the form it is stored in, or `None` if it is not acceptable.
    pub(crate) fn usable_email(&self, email: &str) -> Option<String> {
        let email = validation::normalize(email);
        validation::check_email(&email).is_ok().then_some(email)
    }

    pub(crate) async fn create_new_user(&self, user: NewUser) -> Result<UserRecord, StoreError> {
        self.inner.users.create(user).await
    }

    /// Finds a user by ID, for example to show the members of a team.
    pub async fn find_user_by_id(&self, user_id: &str) -> Result<Option<UserRecord>, AuthError> {
        Ok(self.inner.users.find_by_id(user_id).await?)
    }

    /// Finds a user by username or email.
    pub async fn find_user(&self, name: &str) -> Result<Option<UserRecord>, AuthError> {
        let name = validation::normalize(name);
        // Usernames cannot contain an `@`.
        Ok(if name.contains('@') {
            self.inner.users.find_by_email(&name).await?
        } else {
            self.inner.users.find_by_username(&name).await?
        })
    }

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
    /// [`login_with_email_only`](AccountsConfig::login_with_email_only) is set.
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

    /// Changes a password and ends all logins of the user, including the current one.
    /// After [`with_email`](crate::AccountsBuilder::with_email), it also tells the user by email.
    ///
    /// Wrong current passwords are limited like failed logins. Users without a password,
    /// who log in with a [provider](crate::AccountsBuilder::with_providers), create their first one with
    /// [`request_password_reset`](Self::request_password_reset).
    ///
    /// # Errors
    /// [`AuthError::Unauthorized`] if the login has ended, [`AuthError::Forbidden`] if the
    /// current password is wrong or there is none, [`AuthError::TooManyAttempts`], and
    /// [`AuthError::PasswordTooShort`] or [`AuthError::Invalid`] if the new one is not
    /// acceptable.
    pub async fn change_password(
        &self,
        user: &CurrentUser,
        current: &str,
        new: &str,
    ) -> Result<(), AuthError> {
        let (user, _) = self.open_login(user).await?;
        let user_id = &user.id;
        validation::check_password(new, self.inner.config.min_password_length)?;
        self.check_own_password(&user, current).await?;

        let hash = self.inner.passwords.hash(new).await?;
        // Before too, so that no old login stays open if this stops halfway.
        self.logout_everywhere(user_id).await?;
        self.inner
            .users
            .update(user_id, UserChange::Password(hash))
            .await?;
        // Again, for a login with the old password in between.
        self.logout_everywhere(user_id).await?;
        self.password_changed(&user).await?;
        self.tell_about(user_id, Event::PasswordChanged).await;
        Ok(())
    }

    /// Asks a user who is logged in for their password again.
    pub(crate) async fn check_own_password(
        &self,
        user: &UserRecord,
        password: &str,
    ) -> Result<(), AuthError> {
        if user.password_hash.is_none() {
            return Err(AuthError::Forbidden(
                "you have no password yet, create one with a password reset".into(),
            ));
        }
        // Apart from logins, so strangers have no effect here.
        let attempts = format!("own password: {}", user.id);
        self.inner.limiter.attempt(&attempts, None)?;
        let hash = user.password_hash.as_deref();
        if !self.inner.passwords.verify(password, hash).await? {
            return Err(AuthError::Forbidden("wrong current password".into()));
        }
        self.inner.limiter.succeeded(&attempts, None);
        Ok(())
    }

    /// Changes the username of a user who is logged in, or removes it with `None`.
    ///
    /// The old one is free for others at once, so refer to users by their ID. Access
    /// tokens already issued keep the old one until they expire. To rename someone else,
    /// there is [`AsSystem::change_username`](crate::AsSystem::change_username).
    ///
    /// # Errors
    /// [`AuthError::Unauthorized`] if the login has ended, [`AuthError::UsernameTaken`],
    /// [`AuthError::UsernameLength`], and [`AuthError::Invalid`] if it is not acceptable or
    /// reserved, or is removed although it is
    /// [required](AccountsConfig::username_required) or the user has no email.
    pub async fn change_username(
        &self,
        user: &CurrentUser,
        username: Option<&str>,
    ) -> Result<(), AuthError> {
        let (user, _) = self.open_login(user).await?;
        if let Some(username) = username {
            let username = validation::normalize(username);
            validation::check_reserved(&username, &self.inner.config)?;
        }
        if self.as_system().change_username(&user.id, username).await? {
            Ok(())
        } else {
            Err(AuthError::Unauthorized("user no longer exists"))
        }
    }

    /// Ends the login that `user` is using.
    ///
    /// Cookie sessions stop working at once. For JWTs, refreshing stops, but an
    /// access token already issued works until it expires, 15 minutes by default.
    pub async fn logout(&self, user: &CurrentUser) -> Result<(), AuthError> {
        if let Some(id) = &user.session_id {
            self.inner.sessions.delete(id).await?;
            self.tell_logged_out(&user.id, Some(id)).await;
        }
        Ok(())
    }

    /// Deletes everything about a user. Returns `false` if there is no such user.
    ///
    /// If it stops halfway, the user stays blocked, and calling it again does the rest.
    pub(crate) async fn remove_user(&self, user_id: &str) -> Result<bool, AuthError> {
        // Otherwise they could still log in halfway, without their two-factor login.
        let block = UserChange::Block {
            at: SystemTime::now(),
            until: None,
            reason: Some("being deleted".to_string()),
        };
        self.inner.users.update(user_id, block).await?;
        self.logout_everywhere(user_id).await?;

        // Before the user, in case the table of the app refers to them.
        if let Some(profiles) = &self.user_data {
            profiles.delete(user_id).await?;
        }
        if let Some(teams) = &self.teams {
            teams.store.remove_user(user_id).await?;
        }
        if let Some(providers) = &self.providers {
            providers.store.disconnect_all(user_id).await?;
        }
        if let Some(two_factor) = &self.two_factor {
            two_factor.store.delete(user_id).await?;
        }
        if let Some(email) = &self.email {
            email.verifications.delete_for_user(user_id).await?;
        }
        // Last, so that a second try still finds them.
        let found = self.inner.users.delete(user_id).await?;
        // Again, for a login that started before the block.
        self.logout_everywhere(user_id).await?;
        Ok(found)
    }

    /// Ends every login of a user, with the same limits as [`logout`](Self::logout). Also
    /// those that still wait for a code.
    pub async fn logout_everywhere(&self, user_id: &str) -> Result<(), AuthError> {
        if let Some(two_factor) = &self.two_factor {
            two_factor.store.delete_logins(user_id).await?;
        }
        self.inner.sessions.delete_for_user(user_id).await?;
        self.tell_logged_out(user_id, None).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::accounts::test_utils::{
        PASSWORD, TestUsers, accounts, builder, registration, session, stored_user,
    };
    use crate::generate_secret;
    use crate::{AuthService, LoginLimits, MemorySessions};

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
    async fn users_without_a_password_cannot_change_it() {
        let accounts = accounts();
        let user = stored_user(&accounts).await;
        let ana = session(&accounts, &user).await;
        let change = accounts.change_password(&ana, "", "a new password");
        let Err(AuthError::Forbidden(text)) = change.await else {
            panic!("changed a password that does not exist");
        };
        assert!(text.contains("no password yet"), "{text}");
    }

    #[actix_web::test]
    async fn usernames_and_emails_are_unique() {
        let accounts = accounts();
        let ana = registration("ana", PASSWORD);
        accounts.register(ana.clone(), None).await.unwrap();
        assert!(matches!(
            accounts.register(ana.clone(), None).await,
            Err(AuthError::UsernameTaken)
        ));
        let same_email = Registration {
            username: Some("other".into()),
            ..ana
        };
        assert!(matches!(
            accounts.register(same_email, None).await,
            Err(AuthError::EmailTaken)
        ));
    }

    #[actix_web::test]
    async fn rejects_bad_registrations() {
        let accounts = accounts();
        let long = "x".repeat(73);
        for (name, password) in [
            ("ab", PASSWORD),
            ("аna", PASSWORD), // Cyrillic а
            ("a b c", PASSWORD),
            ("ana@example.com", PASSWORD),
            ("ana", "short"),
            ("ana", &long),
        ] {
            let result = accounts.register(registration(name, password), None).await;
            assert!(result.is_err(), "{name}");
        }

        let no_email = Registration {
            email: None,
            ..registration("ana", PASSWORD)
        };
        assert!(accounts.register(no_email.clone(), None).await.is_err());
        let admin = accounts
            .as_system()
            .create_user(no_email, Role::ADMIN)
            .await;
        assert_eq!(admin.unwrap().role, "admin");
    }

    fn without_username(name: &str) -> Registration {
        Registration {
            username: None,
            ..registration(name, PASSWORD)
        }
    }

    #[actix_web::test]
    async fn usernames_can_be_optional() {
        let required = accounts();
        assert!(matches!(
            required.register(without_username("ana"), None).await,
            Err(AuthError::Invalid("username is required"))
        ));

        let config = AccountsConfig {
            username_required: false,
            email_required: false,
            ..Default::default()
        };
        let accounts = builder().with_config(config).build().unwrap();
        let auth = AuthService::new(generate_secret()).unwrap();
        for name in ["ana", "bob"] {
            let user = accounts.register(without_username(name), None).await;
            assert!(user.unwrap().unwrap().username.is_none());
            let email = format!("{name}@example.com");
            let user = accounts.login(&email, PASSWORD, None).await;
            let user = user.unwrap().into_user().unwrap();
            let tokens = accounts
                .issue_tokens(&auth, &user.logged_in())
                .await
                .unwrap();
            let claims = auth.verify_access_token(&tokens.access_token).unwrap();
            assert!(CurrentUser::from(claims).username.is_none());
        }

        let neither = Registration {
            email: None,
            ..without_username("eva")
        };
        assert!(accounts.register(neither.clone(), None).await.is_err());
        let created = accounts.as_system().create_user(neither, Role::USER).await;
        assert!(created.is_err());
    }

    #[actix_web::test]
    async fn usernames_can_change() {
        let config = AccountsConfig {
            username_required: false,
            ..Default::default()
        };
        let optional = builder().with_config(config).build().unwrap();
        let ana = optional.register(without_username("ana"), None).await;
        let ana = session(&optional, &ana.unwrap().unwrap()).await;
        let bob = registration("bob", PASSWORD);
        optional.register(bob, None).await.unwrap();

        assert!(matches!(
            optional.change_username(&ana, Some("BOB")).await,
            Err(AuthError::UsernameTaken)
        ));
        assert!(optional.change_username(&ana, Some("a b")).await.is_err());
        optional.change_username(&ana, Some("Ana")).await.unwrap();
        assert!(optional.login("ana", PASSWORD, None).await.is_ok());
        optional.change_username(&ana, None).await.unwrap();
        assert!(optional.login("ana", PASSWORD, None).await.is_err());
        let system = optional.as_system();
        for name in [Some("eva"), None] {
            assert!(!system.change_username("nobody", name).await.unwrap());
        }

        // Nobody may end up without any name to log in with.
        let user = session(&optional, &stored_user(&optional).await).await;
        assert!(optional.change_username(&user, None).await.is_err());
        assert!(system.change_username(&user.id, None).await.is_err());
        let required = accounts();
        let user = required.register(registration("ana", PASSWORD), None).await;
        let user = session(&required, &user.unwrap().unwrap()).await;
        assert!(required.change_username(&user, None).await.is_err());
    }

    /// An access token still works for some minutes after a logout or a block.
    #[actix_web::test]
    async fn old_tokens_cannot_change_a_username() {
        let config = AccountsConfig {
            reserved_usernames: vec!["Support"],
            ..Default::default()
        };
        let accounts = builder().with_config(config).build().unwrap();
        let auth = AuthService::new(generate_secret()).unwrap();
        let user = stored_user(&accounts).await;
        let login = async || {
            let tokens = accounts
                .issue_tokens(&auth, &user.logged_in())
                .await
                .unwrap();
            CurrentUser::from(auth.verify_access_token(&tokens.access_token).unwrap())
        };
        let system = accounts.as_system();

        let ana = login().await;
        accounts.change_username(&ana, Some("eva")).await.unwrap();
        accounts.logout(&ana).await.unwrap();
        let ended = accounts.change_username(&ana, Some("ana")).await;
        assert!(matches!(ended, Err(AuthError::Unauthorized(_))));

        let ana = login().await;
        system.block(&ana.id, None, None).await.unwrap();
        assert!(accounts.change_username(&ana, Some("ana")).await.is_err());
        system.unblock(&ana.id).await.unwrap();
        let name = accounts.find_user_by_id(&ana.id).await.unwrap().unwrap();
        assert_eq!(name.username.as_deref(), Some("eva"));

        // Only the app itself gives a reserved name.
        let ana = login().await;
        let reserved = accounts.change_username(&ana, Some(" SUPPORT ")).await;
        assert!(matches!(reserved, Err(AuthError::Invalid(_))));
        assert!(
            system
                .change_username(&ana.id, Some("support"))
                .await
                .unwrap()
        );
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
    async fn deleted_users_are_gone() {
        let accounts = accounts();
        let user = stored_user(&accounts).await;
        let ttl = Duration::from_secs(60);
        let cookie = accounts
            .start_session(&user.logged_in(), ttl)
            .await
            .unwrap();
        assert!(accounts.as_system().delete_user(&user.id).await.unwrap());
        assert!(accounts.session_user(&cookie).await.unwrap().is_none());
        assert!(accounts.find_user("ana").await.unwrap().is_none());
        assert!(!accounts.as_system().delete_user(&user.id).await.unwrap());
    }

    #[actix_web::test]
    async fn nobody_stays_logged_in_if_something_stops_halfway() {
        let users = Arc::new(TestUsers::default());
        let accounts = Accounts::builder(users.clone(), MemorySessions::default());
        let accounts = accounts.build().unwrap();
        let user = accounts.register(registration("ana", PASSWORD), None).await;
        let user = user.unwrap().unwrap();
        let ttl = Duration::from_secs(60);
        let system = accounts.as_system();

        // Changing the password
        let cookie = accounts
            .start_session(&user.logged_in(), ttl)
            .await
            .unwrap();
        let ana = session(&accounts, &user).await;
        users.broken.store(true, Ordering::Relaxed);
        let change = accounts.change_password(&ana, PASSWORD, "battery staple");
        assert!(change.await.is_err());
        assert!(accounts.session_user(&cookie).await.unwrap().is_none());
        assert!(accounts.login("ana", PASSWORD, None).await.is_ok());

        // Deleting the user, which a second try finishes
        assert!(system.delete_user(&user.id).await.is_err());
        let login = accounts.login("ana", PASSWORD, None).await;
        assert!(matches!(login, Err(AuthError::Blocked)));
        users.broken.store(false, Ordering::Relaxed);
        assert!(system.delete_user(&user.id).await.unwrap());
        assert!(accounts.find_user("ana").await.unwrap().is_none());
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

    #[actix_web::test]
    async fn changing_the_password_ends_all_logins() {
        let accounts = accounts();
        let user = accounts.register(registration("ana", PASSWORD), None).await;
        let user = user.unwrap().unwrap();
        let token = accounts
            .start_session(&user.logged_in(), Duration::from_secs(60))
            .await
            .unwrap();
        let ana = session(&accounts, &user).await;
        let change = async |current, new| accounts.change_password(&ana, current, new).await;

        assert!(matches!(
            change("wrong", "new password").await,
            Err(AuthError::Forbidden(_))
        ));
        assert!(accounts.session_user(&token).await.unwrap().is_some());
        change(PASSWORD, "new password").await.unwrap();
        assert!(accounts.session_user(&token).await.unwrap().is_none());
        assert!(accounts.login("ana", PASSWORD, None).await.is_err());
        assert!(accounts.login("ana", "new password", None).await.is_ok());
        // The login that did it has ended too.
        assert!(matches!(
            change("new password", PASSWORD).await,
            Err(AuthError::Unauthorized(_))
        ));
    }
}
