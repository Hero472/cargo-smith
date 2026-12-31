//! Proves that users own their email, with a link or a code.
//!
//! Strangers can call most of this, so neither the answers nor the time they take
//! may depend on whether an account exists.

use std::net::IpAddr;
use std::time::SystemTime;

use aes_gcm::aead::{OsRng, rand_core::RngCore};

use super::links::in_background;
use super::mailer::Message;
use crate::accounts::events::Event;
use crate::accounts::validation;
use crate::auth::password::Passwords;
use crate::common::limiter::Key;
use crate::stores::{Purpose, UserChange, UserRecord, Verification};
use crate::{Accounts, AuthError, AuthService, CurrentUser};

/// For one code.
const MAX_CODE_ATTEMPTS: u32 = 5;
/// For one address, out of a million codes.
const MAX_CODES_A_DAY: u32 = 25;

/// The same answer for every reason, so it does not help with guessing.
const REJECTED: AuthError = AuthError::Invalid("invalid or expired code");
const LINK_REJECTED: AuthError = AuthError::Invalid("this link was used already, or is too old");
const ALREADY_VERIFIED: AuthError = AuthError::Invalid("your email is verified already");

impl Accounts {
    /// Emails a link and a code to verify the user's email, for a user who is logged
    /// in. Links sent before still work, but only the last code does.
    ///
    /// Does nothing if the email is already verified.
    ///
    /// # Errors
    /// [`AuthError::TooManyAttempts`] within a minute of the last message, and
    /// after 5 in a day.
    pub async fn send_verification(&self, user_id: &str) -> Result<(), AuthError> {
        let user = self.inner.users.find_by_id(user_id).await?;
        let user = user.ok_or(AuthError::Unauthorized("user no longer exists"))?;
        self.send_verification_to(&user, Code::generate(&self.inner.passwords).await?)
            .await
    }

    /// Like [`send_verification`](Self::send_verification), for someone who is not
    /// logged in. Call it from a request handler.
    ///
    /// It answers before looking for the account, so neither the result nor the time
    /// tells whether there is one.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] if it is not an email address, and
    /// [`AuthError::TooManyAttempts`] after many requests from the same address.
    pub async fn resend_verification(
        &self,
        email: &str,
        ip: Option<IpAddr>,
    ) -> Result<(), AuthError> {
        self.email_sender()?;
        let email = validation::normalize(email);
        validation::check_email(&email)?;
        self.limit_requests(ip)?;
        let accounts = self.clone();
        in_background(async move {
            let code = Code::generate(&accounts.inner.passwords).await?;
            match accounts.inner.users.find_by_email(&email).await? {
                Some(user) => accounts.send_verification_to(&user, code).await,
                None => Ok(()),
            }
        });
        Ok(())
    }

    /// Verifies an email with the token from the link and the user's password. It
    /// works once.
    ///
    /// The password proves that whoever opens the link is also who registered.
    /// Otherwise someone could register with the email of another person, wait for
    /// them to confirm it, and share the account with them.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] if the token is wrong or expired,
    /// [`AuthError::Forbidden`] if the password is wrong, which does not use up the
    /// link, and [`AuthError::TooManyAttempts`] after repeated wrong passwords.
    pub async fn verify_email(
        &self,
        token: &str,
        password: &str,
        ip: Option<IpAddr>,
    ) -> Result<(), AuthError> {
        let verifications = &self.email_sender()?.verifications;
        let verification = verifications
            .find_by_token(&AuthService::hash(token))
            .await?
            .filter(|v| v.purpose == Purpose::VerifyEmail && v.expires_at > SystemTime::now())
            .ok_or(LINK_REJECTED)?;
        self.finish_verification(verification, password, ip).await
    }

    /// Like [`verify_email`](Self::verify_email), with the last six-digit code. It
    /// works once, and stops working after 5 attempts.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] if the code is wrong for any reason,
    /// [`AuthError::Forbidden`] if only the password is, and
    /// [`AuthError::TooManyAttempts`] after many requests from the same address.
    pub async fn verify_email_code(
        &self,
        email: &str,
        code: &str,
        password: &str,
        ip: Option<IpAddr>,
    ) -> Result<(), AuthError> {
        self.email_sender()?;
        let email = validation::normalize(email);
        validation::check_email(&email)?;
        self.limit_requests(ip)?;

        let verification = self.check_code(&email, code).await?;
        self.finish_verification(verification, password, ip).await
    }

    /// Verifies the email of a user who is logged in, with the last six-digit code. Unlike
    /// [`verify_email_code`](Self::verify_email_code) it needs no password, because they
    /// showed it to log in.
    ///
    /// With tokens, the user has to refresh them before the app notices.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] if the code is wrong for any reason, or the email is verified
    /// already.
    pub async fn verify_own_email(&self, user: &CurrentUser, code: &str) -> Result<(), AuthError> {
        self.email_sender()?;
        let (user, _) = self.open_login(user).await?;
        let Some(email) = user.email.as_deref().filter(|_| user.email_unverified()) else {
            return Err(ALREADY_VERIFIED);
        };
        let verification = self.check_code(email, code).await?;
        if verification.user_id != user.id {
            return Err(REJECTED);
        }
        self.apply_verification(verification).await
    }

    /// Finds the message that a code was sent with, and counts the attempt.
    async fn check_code(&self, email: &str, code: &str) -> Result<Verification, AuthError> {
        let sender = self.email_sender()?;
        // The same for every address, whether or not it has an account.
        let guesses = Key::Name(email.to_string());
        sender.codes.attempt(&[(guesses, MAX_CODES_A_DAY)])?;
        let verifications = &sender.verifications;
        // Without a pending code, every step still runs, so it takes the same time.
        let sent = verifications.find_by_email(email, Purpose::VerifyEmail);
        let last = sent.await?.into_iter().max_by_key(|v| v.sent_at);
        let last = last.filter(|v| {
            let now = SystemTime::now();
            v.sent_at + self.times().verify_code > now && v.expires_at > now
        });
        // Counted before checking, so parallel guesses cannot exceed the limit.
        let token_hash = last.as_ref().map_or("none", |v| &v.token_hash);
        let allowed = verifications.count_attempt(token_hash, MAX_CODE_ATTEMPTS);
        let last = if allowed.await? { last } else { None };
        let code_hash = last.as_ref().and_then(|v| v.code_hash.as_deref());
        let matches = self.inner.passwords.verify(code.trim(), code_hash).await?;

        last.filter(|_| matches).ok_or(REJECTED)
    }

    pub(in crate::accounts) fn verify_in_background(&self, user: UserRecord) {
        let accounts = self.clone();
        in_background(async move {
            let code = Code::generate(&accounts.inner.passwords).await?;
            accounts.send_verification_to(&user, code).await
        });
    }

    /// The rest of [`register`](Self::register), when nobody may notice how long it takes.
    pub(in crate::accounts) fn finish_registration_in_background(
        &self,
        user: UserRecord,
        profile: Option<serde_json::Value>,
    ) {
        let accounts = self.clone();
        in_background(async move {
            let code = Code::generate(&accounts.inner.passwords).await?;
            if let Err(err) = accounts.save_profile(&user, profile.as_ref()).await {
                tracing::error!(error = %err, user_id = %user.id, "could not save a profile");
            }
            let sent = accounts.send_verification_to(&user, code).await;
            accounts.tell(Event::Registered(user)).await;
            sent
        });
    }

    /// Tells the owner of an email that someone tried to register with it.
    pub(in crate::accounts) fn tell_owner_in_background(&self, email: String) {
        let accounts = self.clone();
        in_background(async move {
            // Not used, but a new user would get one.
            Code::generate(&accounts.inner.passwords).await?;
            let sender = accounts.email_sender()?;
            let Some(user) = accounts.inner.users.find_by_email(&email).await? else {
                return Ok(());
            };
            sender.notices.attempt(&[(Key::Name(email.clone()), 1)])?;
            let message = Message::AlreadyRegistered;
            sender.send(&user, &email, message).await
        });
    }

    async fn send_verification_to(&self, user: &UserRecord, code: Code) -> Result<(), AuthError> {
        let sender = self.email_sender()?;
        let Some(address) = &user.email else {
            return Err(AuthError::Invalid("this account has no email"));
        };
        // Invited users have their own link, and no password to show with this one.
        if user.email_verified_at.is_some() || user.is_invited() {
            return Ok(());
        }

        let purpose = Purpose::VerifyEmail;
        let token = self.create_link(user, address, purpose, Some(code.hash));
        let message = Message::VerifyEmail {
            token: token.await?,
            code: code.plain,
        };
        sender.send(user, address, message).await
    }

    async fn finish_verification(
        &self,
        verification: Verification,
        password: &str,
        ip: Option<IpAddr>,
    ) -> Result<(), AuthError> {
        let user = self.inner.users.find_by_id(&verification.user_id).await?;
        let user = user.ok_or(REJECTED)?;
        // Counted per message, so failed logins by strangers have no effect here.
        let limiter = &self.inner.limiter;
        limiter.attempt(&verification.token_hash, ip)?;
        let hash = user.password_hash.as_deref();
        if !self.inner.passwords.verify(password, hash).await? {
            return Err(AuthError::Forbidden("wrong password".into()));
        }
        limiter.succeeded(&verification.token_hash, ip);
        self.apply_verification(verification).await
    }

    /// Whoever used the link or the code has shown that the email is theirs. Returns `false`
    /// if there is no such user any more.
    pub(in crate::accounts) async fn mark_verified(
        &self,
        link: &Verification,
    ) -> Result<bool, AuthError> {
        let change = UserChange::VerifyEmail {
            address: link.email.clone(),
            at: SystemTime::now(),
        };
        Ok(self.inner.users.update(&link.user_id, change).await?)
    }

    async fn apply_verification(&self, verification: Verification) -> Result<(), AuthError> {
        self.use_up(&verification, REJECTED).await?;
        if !self.mark_verified(&verification).await? {
            return Err(REJECTED);
        }
        self.discard_links(&verification.email, verification.purpose)
            .await?;
        Ok(())
    }
}

/// A six-digit code and its hash.
struct Code {
    plain: String,
    hash: String,
}

impl Code {
    async fn generate(passwords: &Passwords) -> Result<Self, AuthError> {
        let plain = random_digits();
        // There are few codes, so a fast hash could be reversed by trying them all.
        let hash = passwords.hash(&plain).await?;
        Ok(Self { plain, hash })
    }
}

fn random_digits() -> String {
    // The largest multiple of a million, so that every code is equally likely.
    const LIMIT: u32 = u32::MAX - u32::MAX % 1_000_000;
    loop {
        let number = OsRng.next_u32();
        if number < LIMIT {
            return format!("{:06}", number % 1_000_000);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use actix_web::rt;

    use super::*;
    use crate::accounts::messages::links::{RESEND_AFTER, max_links};
    use crate::accounts::test_utils::{self, EMAIL, Inbox, PASSWORD, builder, registration};
    use crate::{AccountsConfig, LoginLimits, MemoryVerifications, Registration, RequestLimits};

    /// Ana has registered and received the first message.
    async fn setup() -> (Accounts, Inbox, UserRecord) {
        let inbox = Inbox::default();
        let config = AccountsConfig {
            verified_email_required: true,
            ..Default::default()
        };
        let accounts = builder()
            .with_config(config)
            .with_email(MemoryVerifications::default(), inbox.clone())
            .build()
            .unwrap();
        let user = accounts.register(registration("ana", PASSWORD), None).await;
        inbox.wait_for(1).await;
        (accounts, inbox, user.unwrap().unwrap())
    }

    async fn sent(accounts: &Accounts) -> Vec<Verification> {
        let store = &accounts.email_sender().unwrap().verifications;
        let sent = store.find_by_email(EMAIL, Purpose::VerifyEmail).await;
        sent.unwrap()
    }

    /// Changes what was sent, for example to pretend that time passed.
    async fn edit(accounts: &Accounts, change: impl Fn(&mut Verification)) {
        let store = &accounts.email_sender().unwrap().verifications;
        for mut verification in sent(accounts).await {
            store.take(&verification.token_hash).await.unwrap();
            change(&mut verification);
            store.create(verification).await.unwrap();
        }
    }

    const CODE_TTL: Duration = Duration::from_secs(10 * 60);
    const LINK_TTL: Duration = Duration::from_secs(24 * 60 * 60);
    const MAX_SENT: usize = max_links(Purpose::VerifyEmail);

    fn a_minute_ago(v: &mut Verification) {
        v.sent_at -= RESEND_AFTER;
    }

    #[actix_web::test]
    async fn link_verifies_once_and_allows_login() {
        let (accounts, inbox, _) = setup().await;
        assert!(accounts.login("ana", PASSWORD, None).await.is_err());
        let (token, code) = inbox.secrets(1).await;
        assert!(
            accounts
                .verify_email("wrong", PASSWORD, None)
                .await
                .is_err()
        );
        accounts.verify_email(&token, PASSWORD, None).await.unwrap();
        assert!(accounts.verify_email(&token, PASSWORD, None).await.is_err());
        assert!(
            accounts
                .verify_email_code(EMAIL, &code, PASSWORD, None)
                .await
                .is_err()
        );
        let user = accounts.login("ana", PASSWORD, None).await.unwrap();
        let user = user.into_user().unwrap();
        assert!(user.email_verified_at.is_some());

        // Nothing left to verify.
        accounts.send_verification(&user.id).await.unwrap();
        assert_eq!(inbox.count(), 1);
    }

    #[actix_web::test]
    async fn code_verifies_but_not_after_five_mistakes() {
        let (accounts, inbox, _) = setup().await;
        let (token, code) = inbox.secrets(1).await;
        assert_eq!(code.len(), 6);
        let verify = async |email, code| {
            accounts
                .verify_email_code(email, code, PASSWORD, None)
                .await
        };
        assert!(verify("eva@example.com", &code).await.is_err());
        for _ in 0..MAX_CODE_ATTEMPTS {
            assert!(verify(EMAIL, "wrong").await.is_err());
        }
        assert!(verify(EMAIL, &code).await.is_err());

        edit(&accounts, |v| v.code_attempts = 0).await;
        verify(" ANA@example.com", &code).await.unwrap();
        assert!(accounts.verify_email(&token, PASSWORD, None).await.is_err());
    }

    /// Someone who registers with the email of another person must not get it
    /// verified by them: they would share the account.
    #[actix_web::test]
    async fn only_who_registered_can_verify() {
        let (accounts, inbox, _) = setup().await;
        let (token, code) = inbox.secrets(1).await;
        let wrong = "not the password";
        for result in [
            accounts.verify_email(&token, wrong, None).await,
            accounts.verify_email_code(EMAIL, &code, wrong, None).await,
        ] {
            assert!(matches!(result, Err(AuthError::Forbidden(_))));
        }
        let user = accounts.find_user("ana").await.unwrap().unwrap();
        assert!(user.email_verified_at.is_none());

        // A typing mistake does not use up the link.
        accounts.verify_email(&token, PASSWORD, None).await.unwrap();
    }

    #[actix_web::test]
    async fn limits_passwords_tried_with_a_link() {
        let config = AccountsConfig {
            login_limits: LoginLimits {
                per_account_and_ip: 1,
                ..Default::default()
            },
            ..Default::default()
        };
        let inbox = Inbox::default();
        let accounts = builder()
            .with_config(config)
            .with_email(MemoryVerifications::default(), inbox.clone())
            .build()
            .unwrap();
        let ana = registration("ana", PASSWORD);
        accounts.register(ana, None).await.unwrap();
        let (token, _) = inbox.secrets(1).await;
        // Strangers who fail to log in do not affect the link.
        assert!(accounts.login(EMAIL, "wrong", None).await.is_err());
        assert!(matches!(
            accounts.verify_email(&token, "wrong", None).await,
            Err(AuthError::Forbidden(_))
        ));
        assert!(matches!(
            accounts.verify_email(&token, PASSWORD, None).await,
            Err(AuthError::TooManyAttempts { .. })
        ));
    }

    #[actix_web::test]
    async fn codes_and_links_expire() {
        let (accounts, inbox, _) = setup().await;
        let (token, code) = inbox.secrets(1).await;
        edit(&accounts, |v| v.sent_at -= CODE_TTL).await;
        assert!(
            accounts
                .verify_email_code(EMAIL, &code, PASSWORD, None)
                .await
                .is_err()
        );
        edit(&accounts, |v| v.expires_at -= LINK_TTL).await;
        assert!(accounts.verify_email(&token, PASSWORD, None).await.is_err());
    }

    #[actix_web::test]
    async fn strangers_cannot_break_a_link() {
        let (accounts, inbox, _) = setup().await;
        let (token, old_code) = inbox.secrets(1).await;
        edit(&accounts, a_minute_ago).await;
        accounts.resend_verification(EMAIL, None).await.unwrap();
        let (_, new_code) = inbox.secrets(2).await;
        if old_code != new_code {
            let old = accounts
                .verify_email_code(EMAIL, &old_code, PASSWORD, None)
                .await;
            assert!(old.is_err());
        }
        edit(&accounts, |v| v.code_attempts = MAX_CODE_ATTEMPTS).await;

        accounts.verify_email(&token, PASSWORD, None).await.unwrap();
        assert!(sent(&accounts).await.is_empty(), "the rest is cleaned up");
    }

    #[actix_web::test]
    async fn limits_messages_per_address() {
        let (accounts, inbox, user) = setup().await;
        let limited = async || {
            let result = accounts.send_verification(&user.id).await;
            matches!(result, Err(AuthError::TooManyAttempts { .. }))
        };
        assert!(limited().await);
        for _ in 1..MAX_SENT {
            edit(&accounts, a_minute_ago).await;
            assert!(!limited().await);
        }
        edit(&accounts, a_minute_ago).await;
        assert!(limited().await);
        assert_eq!(inbox.count(), MAX_SENT);

        edit(&accounts, |v| v.expires_at -= LINK_TTL).await;
        assert!(!limited().await);
    }

    #[actix_web::test]
    async fn simultaneous_requests_send_one_message() {
        let (accounts, inbox, user) = setup().await;
        edit(&accounts, a_minute_ago).await;
        let jobs: Vec<_> = (0..10)
            .map(|_| {
                let (accounts, id) = (accounts.clone(), user.id.clone());
                rt::spawn(async move { accounts.send_verification(&id).await })
            })
            .collect();
        let mut successes = 0;
        for job in jobs {
            successes += usize::from(job.await.unwrap().is_ok());
        }
        assert_eq!((successes, inbox.count()), (1, 2));
    }

    /// Each step a stranger can take must look the same as for a free email.
    #[actix_web::test]
    async fn taken_emails_look_like_free_ones() {
        let (accounts, inbox, _) = setup().await;
        let taken = Registration {
            email: Some(EMAIL.into()),
            ..registration("eva", "another password")
        };
        assert!(
            accounts
                .register(taken.clone(), None)
                .await
                .unwrap()
                .is_none()
        );
        let notice = inbox.wait_for(2).await;
        assert!(matches!(notice.message, Message::AlreadyRegistered));
        let free = registration("bob", "another password");
        assert!(accounts.register(free, None).await.unwrap().is_some());

        let mut answers = vec![];
        for email in [EMAIL, "bob@example.com", "nobody@example.com"] {
            let login = accounts.login(email, "another password", None).await;
            let code = accounts
                .verify_email_code(email, "wrong", PASSWORD, None)
                .await;
            accounts.resend_verification(email, None).await.unwrap();
            let (Err(login), Err(code)) = (login, code) else {
                panic!("{email} was accepted");
            };
            answers.push((login.to_string(), code.to_string()));
        }
        assert!(answers.iter().all(|answer| *answer == answers[0]));

        // A taken username is reported whatever the email is.
        for email in [EMAIL, "free@example.com"] {
            let registration = Registration {
                username: Some("ana".into()),
                email: Some(email.into()),
                ..taken.clone()
            };
            assert!(matches!(
                accounts.register(registration, None).await,
                Err(AuthError::UsernameTaken)
            ));
        }
    }

    #[actix_web::test]
    async fn the_owner_is_told_once_a_day() {
        let (accounts, inbox, _) = setup().await;
        for username in ["eva", "bob"] {
            let taken = Registration {
                email: Some(EMAIL.into()),
                ..registration(username, PASSWORD)
            };
            accounts.register(taken, None).await.unwrap();
            inbox.wait_for(2).await;
        }
        rt::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(inbox.count(), 2);
    }

    #[actix_web::test]
    async fn limits_requests_per_ip() {
        let config = AccountsConfig {
            request_limits: RequestLimits {
                per_ip: 3,
                ..Default::default()
            },
            ..Default::default()
        };
        let accounts = builder()
            .with_config(config)
            .with_email(MemoryVerifications::default(), Inbox::default())
            .build()
            .unwrap();
        let ip = Some(IpAddr::from([1, 2, 3, 4]));
        accounts
            .register(registration("ana", PASSWORD), ip)
            .await
            .unwrap();
        accounts.resend_verification(EMAIL, ip).await.unwrap();
        let code = accounts
            .verify_email_code(EMAIL, "wrong", PASSWORD, ip)
            .await;
        assert!(matches!(code, Err(AuthError::Invalid(_))));
        assert!(matches!(
            accounts.resend_verification(EMAIL, ip).await,
            Err(AuthError::TooManyAttempts { .. })
        ));
        accounts.resend_verification(EMAIL, None).await.unwrap();
    }

    #[actix_web::test]
    async fn does_not_verify_a_changed_email() {
        let (accounts, inbox, user) = setup().await;
        let change = UserChange::Email {
            address: "new@example.com".into(),
            verified_at: None,
        };
        accounts.inner.users.update(&user.id, change).await.unwrap();
        let (token, _) = inbox.secrets(1).await;
        assert!(accounts.verify_email(&token, PASSWORD, None).await.is_err());
        let user = accounts.find_user("ana").await.unwrap().unwrap();
        assert!(user.email_verified_at.is_none());
    }

    #[actix_web::test]
    async fn new_logins_are_told_to_verified_users() {
        let inbox = Inbox::default();
        let accounts = builder()
            .with_email(MemoryVerifications::default(), inbox.clone())
            .build()
            .unwrap();
        let mut user = test_utils::stored_user(&accounts).await;
        let ttl = Duration::from_secs(60);
        let hours_ago = |hours: u64| SystemTime::now() - Duration::from_secs(hours * 60 * 60);
        user.email = Some(EMAIL.into());

        for verified in [None, Some(hours_ago(0))] {
            user.email_verified_at = verified;
            accounts
                .start_session(&user.logged_in(), ttl)
                .await
                .unwrap();
        }
        rt::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(inbox.count(), 0);

        user.email_verified_at = Some(hours_ago(1));
        for _ in 0..8 {
            accounts
                .start_session(&user.logged_in(), ttl)
                .await
                .unwrap();
        }
        let message = inbox.wait_for(5).await.message;
        assert!(matches!(message, Message::NewLogin(_)));
        rt::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(inbox.count(), 5, "limited, not to flood the inbox");

        let quiet = AccountsConfig {
            login_emails: false,
            ..AccountsConfig::default()
        };
        let inbox = Inbox::default();
        let accounts = builder()
            .with_config(quiet)
            .with_email(MemoryVerifications::default(), inbox.clone())
            .build()
            .unwrap();
        accounts
            .start_session(&user.logged_in(), ttl)
            .await
            .unwrap();
        rt::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(inbox.count(), 0);
    }
}
