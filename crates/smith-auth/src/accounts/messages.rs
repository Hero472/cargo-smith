//! Sends emails with links, and limits how many.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use actix_web::rt;

use super::Accounts;
use super::limiter::Limiter;
use super::mailer::{Email, Mailer, Message};
use crate::common::lock;
use crate::stores::{Purpose, UserRecord, Verification, VerificationStore};
use crate::{AuthError, AuthService, generate_secret};

const HOUR: Duration = Duration::from_secs(60 * 60);
/// The shortest time between two links to one address for the same purpose.
pub(super) const RESEND_AFTER: Duration = Duration::from_secs(60);
/// At most one "you already have an account" in this time.
const NOTICE_WINDOW: Duration = Duration::from_secs(24 * 60 * 60);

/// How long a link works, and how many can be sent to one address in that time.
///
/// Whoever reaches the limit still has a link that works, so strangers who request
/// links cannot leave the user without one.
pub(super) const fn limits(purpose: Purpose) -> (Duration, usize) {
    match purpose {
        Purpose::VerifyEmail => (HOUR.saturating_mul(24), 5),
        Purpose::ResetPassword => (HOUR, 3),
    }
}

pub(super) struct EmailSender {
    pub(super) verifications: Box<dyn VerificationStore>,
    mailer: Box<dyn Mailer>,
    /// Links that are being created.
    preparing: Mutex<HashSet<(String, Purpose)>>,
    pub(super) notices: Limiter,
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

    pub async fn send(
        &self,
        user: &UserRecord,
        address: &str,
        message: Message,
    ) -> Result<(), AuthError> {
        let email = Email {
            to: address.to_string(),
            username: user.username.clone(),
            message,
        };
        Ok(self.mailer.send(email).await?)
    }
}

impl Accounts {
    pub(super) fn email_sender(&self) -> Result<&EmailSender, AuthError> {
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

    /// Stores a new link for an address and returns its token, unless too many were
    /// sent already.
    pub(super) async fn create_link(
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
        let (ttl, max) = limits(purpose);
        let sent = sender.verifications.find_by_email(address, purpose);
        check_sent(&sent.await?, max, now)?;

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

    /// Makes all links sent to an address for a purpose stop working.
    pub(super) async fn discard_links(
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
pub(super) fn in_background(job: impl Future<Output = Result<(), AuthError>> + 'static) {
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
