//! Sends emails with links, and limits how many.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use actix_web::rt;

use super::mailer::{Email, Mailer, Message};
use crate::accounts::events::Event;
use crate::common::limiter::{Key, Limiter};
use crate::common::lock;
use crate::stores::{Purpose, UserRecord, Verification, VerificationStore};
use crate::{Accounts, AuthError, AuthService, LoginDetails, generate_secret};

/// The shortest time between two links to one address for the same purpose.
pub(in crate::accounts) const RESEND_AFTER: Duration = Duration::from_secs(60);
/// Whoever verified their address this recently is logging in for the first time.
const JUST_VERIFIED: Duration = Duration::from_secs(5 * 60);
/// Enough to notice, without flooding the inbox of someone whose script logs in each time.
const LOGIN_EMAILS_PER_HOUR: u32 = 5;
const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// How many links that still work can be sent to one address.
///
/// Whoever reaches the limit still has a link that works, so strangers who request
/// links cannot leave the user without one.
pub(in crate::accounts) const fn max_links(purpose: Purpose) -> usize {
    match purpose {
        Purpose::VerifyEmail | Purpose::Invitation => 5,
        Purpose::ResetPassword => 3,
    }
}

pub(in crate::accounts) struct EmailSender {
    pub(in crate::accounts) verifications: Box<dyn VerificationStore>,
    mailer: Box<dyn Mailer>,
    /// Links that are being created.
    preparing: Mutex<HashSet<(String, Purpose)>>,
    /// At most one "you already have an account" a day.
    pub(in crate::accounts) notices: Limiter,
    /// Emails about new logins to one user in an hour.
    logins: Limiter,
    /// Guesses of the code for one address in a day, however short the links work.
    pub(in crate::accounts) codes: Limiter,
}

impl EmailSender {
    pub fn new(verifications: impl VerificationStore, mailer: impl Mailer) -> Self {
        Self {
            verifications: Box::new(verifications),
            mailer: Box::new(mailer),
            preparing: Mutex::default(),
            notices: Limiter::new(DAY),
            logins: Limiter::new(HOUR),
            codes: Limiter::new(DAY),
        }
    }

    /// Makes all links and codes of a user stop working.
    pub(crate) async fn forget_user(&self, user_id: &str) -> Result<(), AuthError> {
        self.verifications.delete_for_user(user_id).await?;
        Ok(())
    }

    pub async fn send(
        &self,
        user: &UserRecord,
        address: &str,
        message: Message,
    ) -> Result<(), AuthError> {
        let email = Email {
            user_id: user.id.clone(),
            to: address.to_string(),
            username: user.username.clone(),
            message,
        };
        Ok(self.mailer.send(email).await?)
    }
}

impl Accounts {
    pub(in crate::accounts) fn email_sender(&self) -> Result<&EmailSender, AuthError> {
        self.email.as_deref().ok_or(AuthError::EmailNotConfigured)
    }

    /// Sends a message to a user, if they have an email and emails are set up.
    pub(crate) fn notify_in_background(&self, user: &UserRecord, message: Message) {
        let (Some(_), Some(address)) = (&self.email, user.email.clone()) else {
            return;
        };
        let (accounts, user) = (self.clone(), user.clone());
        in_background(async move {
            let sender = accounts.email_sender()?;
            sender.send(&user, &address, message).await
        });
    }

    /// Tells the event and the user that someone logged in.
    pub(in crate::accounts) async fn logged_in(&self, user: &UserRecord) {
        self.tell(Event::LoggedIn(user.clone())).await;

        let now = SystemTime::now();
        // Strangers can own an address that was not verified.
        let known = user
            .email_verified_at
            .is_some_and(|at| at + JUST_VERIFIED < now);
        let Some(sender) = &self.email else { return };
        let key = [(Key::Name(user.id.clone()), LOGIN_EMAILS_PER_HOUR)];
        if known && self.inner.config.login_emails && sender.logins.attempt(&key).is_ok() {
            self.notify_in_background(user, Message::NewLogin(LoginDetails::new(now)));
        }
    }

    /// Stores a new link for an address and returns its token, unless too many were
    /// sent already.
    pub(in crate::accounts) async fn create_link(
        &self,
        user: &UserRecord,
        address: &str,
        purpose: Purpose,
        code_hash: Option<String>,
    ) -> Result<String, AuthError> {
        let sender = self.email_sender()?;
        // Otherwise simultaneous requests would all pass the check below.
        let _preparing = Preparing::start(&sender.preparing, address, purpose)?;

        let now = SystemTime::now();
        let times = self.times();
        let ttl = match purpose {
            Purpose::VerifyEmail => times.verify_link,
            Purpose::ResetPassword => times.reset_link,
            Purpose::Invitation => times.invitation,
        };
        let sent = sender.verifications.find_by_email(address, purpose);
        check_sent(&sent.await?, max_links(purpose), now)?;

        // Only hashes are stored.
        let token = generate_secret();
        let verification = Verification {
            user_id: user.id.clone(),
            purpose,
            email: address.to_string(),
            token_hash: AuthService::hash(&token),
            code_hash,
            code_attempts: 0,
            sent_at: now,
            expires_at: now + ttl,
        };
        sender.verifications.create(verification).await?;
        Ok(token)
    }

    /// Finds a link that still works and its user, who must still have the same email.
    pub(in crate::accounts) async fn find_link(
        &self,
        token: &str,
        purpose: Purpose,
        rejected: AuthError,
    ) -> Result<(Verification, UserRecord), AuthError> {
        let verifications = &self.email_sender()?.verifications;
        let link = verifications
            .find_by_token(&AuthService::hash(token))
            .await?
            .filter(|link| link.purpose == purpose && link.expires_at > SystemTime::now());
        let Some(link) = link else {
            return Err(rejected);
        };
        let user = self.find_user_by_id(&link.user_id).await?;
        match user.filter(|user| user.email.as_ref() == Some(&link.email)) {
            Some(user) => Ok((link, user)),
            None => Err(rejected),
        }
    }

    /// Uses up a link, which only one of several requests can do.
    pub(in crate::accounts) async fn use_up(
        &self,
        link: &Verification,
        rejected: AuthError,
    ) -> Result<(), AuthError> {
        let verifications = &self.email_sender()?.verifications;
        if verifications.take(&link.token_hash).await? {
            Ok(())
        } else {
            Err(rejected)
        }
    }

    /// Makes all links sent to an address for a purpose stop working.
    pub(in crate::accounts) async fn discard_links(
        &self,
        address: &str,
        purpose: Purpose,
    ) -> Result<(), AuthError> {
        let verifications = &self.email_sender()?.verifications;
        for link in verifications.find_by_email(address, purpose).await? {
            verifications.take(&link.token_hash).await?;
        }
        Ok(())
    }
}

/// Runs a job without making the request wait, so its duration reveals nothing.
///
/// Heavy work in it can still slow down the next request. Do it before finding out
/// whether the account exists, not after.
pub(in crate::accounts) fn in_background(
    job: impl Future<Output = Result<(), AuthError>> + 'static,
) {
    rt::spawn(async move {
        match job.await {
            Ok(()) | Err(AuthError::TooManyAttempts { .. }) => {}
            Err(err) => tracing::error!(error = %err, "could not send an email"),
        }
    });
}

/// Keeps a link in the set until dropped.
struct Preparing<'a> {
    links: &'a Mutex<HashSet<(String, Purpose)>>,
    link: (String, Purpose),
}

impl<'a> Preparing<'a> {
    fn start(
        links: &'a Mutex<HashSet<(String, Purpose)>>,
        address: &str,
        purpose: Purpose,
    ) -> Result<Self, AuthError> {
        let link = (address.to_string(), purpose);
        if !lock(links).insert(link.clone()) {
            return Err(AuthError::TooManyAttempts {
                retry_after: RESEND_AFTER.as_secs(),
            });
        }
        Ok(Self { links, link })
    }
}

impl Drop for Preparing<'_> {
    fn drop(&mut self) {
        lock(self.links).remove(&self.link);
    }
}

/// Whether another link may be sent, given the ones before.
fn check_sent(sent: &[Verification], max: usize, now: SystemTime) -> Result<(), AuthError> {
    let active = || sent.iter().filter(|v| v.expires_at > now);
    if let Some(last) = active().map(|v| v.sent_at).max() {
        wait_until(last + RESEND_AFTER, now)?;
    }
    if active().count() >= max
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
