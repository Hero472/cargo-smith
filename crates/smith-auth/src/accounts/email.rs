//! Proves that users own their email, with a link or a code.
//!
//! Strangers can call most of this, so neither the answers nor the time they take
//! may depend on whether an account exists.

use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use actix_web::rt;
use aes_gcm::aead::{OsRng, rand_core::RngCore};

use super::limiter::{Key, Limiter};
use super::mailer::{Email, Mailer, Message};
use super::{Accounts, validation};
use crate::auth::password;
use crate::common::lock;
use crate::stores::{Purpose, UserChange, UserRecord, Verification, VerificationStore};
use crate::{AuthError, AuthService, generate_secret};

const LINK_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const CODE_TTL: Duration = Duration::from_secs(10 * 60);
/// Together with `MAX_SENT` this allows 25 guesses a day out of a million codes.
const MAX_CODE_ATTEMPTS: u32 = 5;

/// Messages to one address, so that nobody can flood an inbox. Messages are counted
/// while their links work, which is for `LINK_TTL`.
const RESEND_AFTER: Duration = Duration::from_secs(60);
const MAX_SENT: usize = 5;
/// At most one "you already have an account" in this time.
const NOTICE_WINDOW: Duration = Duration::from_secs(24 * 60 * 60);

/// The same answer for every reason, so it does not help with guessing.
const REJECTED: AuthError = AuthError::Invalid("invalid or expired code");

pub(super) struct EmailSender {
    pub(super) verifications: Box<dyn VerificationStore>,
    mailer: Box<dyn Mailer>,
    /// Addresses a message is being prepared for.
    preparing: Mutex<HashSet<String>>,
    notices: Limiter,
}

impl EmailSender {
    pub fn new(verifications: impl VerificationStore, mailer: impl Mailer) -> Self {
        Self {
            verifications: Box::new(verifications),
            mailer: Box::new(mailer),
            preparing: Mutex::default(),
            notices: Limiter::new(NOTICE_WINDOW),
        }
    }
}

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
        self.send_verification_to(&user, Code::generate().await?)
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
            let code = Code::generate().await?;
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
            .ok_or(REJECTED)?;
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
        let verifications = &self.email_sender()?.verifications;
        let email = validation::normalize(email);
        validation::check_email(&email)?;
        self.limit_requests(ip)?;

        // Without a pending code, every step still runs, so it takes the same time.
        let sent = verifications.find_by_email(&email, Purpose::VerifyEmail);
        let last = sent.await?.into_iter().max_by_key(|v| v.sent_at);
        let last = last.filter(|v| v.sent_at + CODE_TTL > SystemTime::now());
        // Counted before checking, so parallel guesses cannot exceed the limit.
        let token_hash = last.as_ref().map_or("none", |v| &v.token_hash);
        let allowed = verifications.count_attempt(token_hash, MAX_CODE_ATTEMPTS);
        let last = if allowed.await? { last } else { None };
        let code_hash = last.as_ref().map(|v| v.code_hash.as_str());
        let matches = password::verify_async(code.trim(), code_hash).await?;

        let verification = last.filter(|_| matches).ok_or(REJECTED)?;
        self.finish_verification(verification, password, ip).await
    }

    pub(super) fn verify_in_background(&self, user: UserRecord) {
        let accounts = self.clone();
        in_background(async move {
            let code = Code::generate().await?;
            accounts.send_verification_to(&user, code).await
        });
    }

    /// Tells the owner of an email that someone tried to register with it.
    pub(super) fn tell_owner_in_background(&self, email: String) {
        let accounts = self.clone();
        in_background(async move {
            // Not used, but a new user would get one.
            Code::generate().await?;
            let sender = accounts.email_sender()?;
            let Some(user) = accounts.inner.users.find_by_email(&email).await? else {
                return Ok(());
            };
            sender.notices.attempt(&[(Key::Name(email.clone()), 1)])?;
            let email = Email {
                to: email,
                username: user.username,
                message: Message::AlreadyRegistered,
            };
            Ok(sender.mailer.send(email).await?)
        });
    }

    async fn send_verification_to(&self, user: &UserRecord, code: Code) -> Result<(), AuthError> {
        let sender = self.email_sender()?;
        let Some(address) = &user.email else {
            return Err(AuthError::Invalid("this account has no email"));
        };
        if user.email_verified_at.is_some() {
            return Ok(());
        }

        let message = {
            // Otherwise simultaneous requests would all pass the check below.
            let _preparing = Preparing::start(&sender.preparing, address)?;

            // 1. Check that not too many were sent
            let now = SystemTime::now();
            let sent = sender
                .verifications
                .find_by_email(address, Purpose::VerifyEmail);
            check_sent(&sent.await?, now)?;

            // 2. Store the hashes
            let token = generate_secret();
            let verification = Verification {
                user_id: user.id.clone(),
                purpose: Purpose::VerifyEmail,
                email: address.clone(),
                token_hash: AuthService::hash(&token),
                code_hash: code.hash,
                code_attempts: 0,
                sent_at: now,
                expires_at: now + LINK_TTL,
            };
            sender.verifications.create(verification).await?;
            Message::VerifyEmail {
                token,
                code: code.plain,
            }
        };

        // 3. Send the secrets
        let email = Email {
            to: address.clone(),
            username: user.username.clone(),
            message,
        };
        Ok(sender.mailer.send(email).await?)
    }

    async fn finish_verification(
        &self,
        verification: Verification,
        password: &str,
        ip: Option<IpAddr>,
    ) -> Result<(), AuthError> {
        let verifications = &self.email_sender()?.verifications;
        let user = self.inner.users.find_by_id(&verification.user_id).await?;
        let user = user.ok_or(REJECTED)?;
        // Counted per message, so failed logins by strangers have no effect here.
        let limiter = &self.inner.limiter;
        limiter.attempt(&verification.token_hash, ip)?;
        if !password::verify_async(password, user.password_hash.as_deref()).await? {
            return Err(AuthError::Forbidden("wrong password".into()));
        }
        limiter.succeeded(&verification.token_hash, ip);

        if !verifications.take(&verification.token_hash).await? {
            return Err(REJECTED);
        }
        let change = UserChange::VerifyEmail {
            address: verification.email.clone(),
            at: SystemTime::now(),
        };
        let users = &self.inner.users;
        if !users.update(&verification.user_id, change).await? {
            return Err(REJECTED);
        }
        // The other messages have no use anymore.
        let others = verifications.find_by_email(&verification.email, verification.purpose);
        for other in others.await? {
            verifications.take(&other.token_hash).await?;
        }
        Ok(())
    }

    fn email_sender(&self) -> Result<&EmailSender, AuthError> {
        self.email.as_deref().ok_or(AuthError::EmailNotConfigured)
    }
}

/// Runs a job without making the request wait, so its duration reveals nothing.
///
/// Heavy work in it can still slow down the next request. That is why jobs generate
/// a [`Code`] before they know whether they need one.
fn in_background(job: impl Future<Output = Result<(), AuthError>> + 'static) {
    rt::spawn(async move {
        match job.await {
            Ok(()) | Err(AuthError::TooManyAttempts { .. }) => {}
            Err(err) => tracing::error!(error = %err, "could not send an email"),
        }
    });
}

/// Keeps an address in the set until dropped.
struct Preparing<'a> {
    addresses: &'a Mutex<HashSet<String>>,
    address: &'a str,
}

impl<'a> Preparing<'a> {
    fn start(addresses: &'a Mutex<HashSet<String>>, address: &'a str) -> Result<Self, AuthError> {
        if !lock(addresses).insert(address.to_string()) {
            return Err(AuthError::TooManyAttempts {
                retry_after: RESEND_AFTER.as_secs(),
            });
        }
        Ok(Self { addresses, address })
    }
}

impl Drop for Preparing<'_> {
    fn drop(&mut self) {
        lock(self.addresses).remove(self.address);
    }
}

/// Whether another message may be sent, given the ones before.
fn check_sent(sent: &[Verification], now: SystemTime) -> Result<(), AuthError> {
    let active = || sent.iter().filter(|v| v.expires_at > now);
    if let Some(last) = active().map(|v| v.sent_at).max() {
        wait_until(last + RESEND_AFTER, now)?;
    }
    if active().count() >= MAX_SENT
        && let Some(first_ends) = active().map(|v| v.expires_at).min()
    {
        wait_until(first_ends, now)?;
    }
    Ok(())
}

fn wait_until(time: SystemTime, now: SystemTime) -> Result<(), AuthError> {
    match time.duration_since(now) {
        Ok(left) if !left.is_zero() => Err(AuthError::TooManyAttempts {
            retry_after: left.as_secs() + 1,
        }),
        _ => Ok(()),
    }
}

/// A six-digit code and its hash.
struct Code {
    plain: String,
    hash: String,
}

impl Code {
    async fn generate() -> Result<Self, AuthError> {
        let plain = random_digits();
        // There are few codes, so a fast hash could be reversed by trying them all.
        let hash = password::hash_async(&plain).await?;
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
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;

    use super::*;
    use crate::accounts::mailer::MailError;
    use crate::accounts::test_utils::{PASSWORD, registration};
    use crate::{
        AccountsConfig, LoginLimits, MemorySessions, MemoryUsers, MemoryVerifications,
        Registration, RequestLimits,
    };

    const EMAIL: &str = "ana@example.com";

    #[derive(Clone, Default)]
    struct Inbox(Arc<Mutex<Vec<Email>>>);

    #[async_trait]
    impl Mailer for Inbox {
        async fn send(&self, email: Email) -> Result<(), MailError> {
            lock(&self.0).push(email);
            Ok(())
        }
    }

    impl Inbox {
        /// Waits for the message number `count`, which is sent in the background.
        async fn wait_for(&self, count: usize) -> Email {
            for _ in 0..1000 {
                if let Some(email) = lock(&self.0).get(count - 1) {
                    assert_eq!((&*email.to, &*email.username), (EMAIL, "ana"));
                    return email.clone();
                }
                rt::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("message {count} did not arrive");
        }

        async fn secrets(&self, count: usize) -> (String, String) {
            match self.wait_for(count).await.message {
                Message::VerifyEmail { token, code } => (token, code),
                Message::AlreadyRegistered => panic!("not a verification"),
            }
        }

        fn count(&self) -> usize {
            lock(&self.0).len()
        }
    }

    /// Ana has registered and received the first message.
    async fn setup() -> (Accounts, Inbox, UserRecord) {
        let inbox = Inbox::default();
        let config = AccountsConfig {
            verified_email_required: true,
            ..Default::default()
        };
        let accounts =
            Accounts::with_config(MemoryUsers::default(), MemorySessions::default(), config)
                .with_email(MemoryVerifications::default(), inbox.clone());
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
                per_account: 1,
                ..Default::default()
            },
            ..Default::default()
        };
        let inbox = Inbox::default();
        let accounts =
            Accounts::with_config(MemoryUsers::default(), MemorySessions::default(), config)
                .with_email(MemoryVerifications::default(), inbox.clone());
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
                username: "ana".into(),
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
        let accounts =
            Accounts::with_config(MemoryUsers::default(), MemorySessions::default(), config)
                .with_email(MemoryVerifications::default(), Inbox::default());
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
}
