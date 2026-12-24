use async_trait::async_trait;

/// Sends emails. Implement it with SMTP or the service you use.
///
/// Requests that anyone can make do not wait for it, because the time it takes
/// would tell whether there was something to send. Failures are logged.
#[async_trait]
pub trait Mailer: Send + Sync + 'static {
    async fn send(&self, email: Email) -> Result<(), MailError>;
}

/// An email to write and send.
///
/// Not printable with `{:?}`, because it contains secrets.
#[derive(Clone)]
pub struct Email {
    pub to: String,
    pub username: String,
    pub message: Message,
}

/// What an [`Email`] is about.
#[derive(Clone)]
#[non_exhaustive]
pub enum Message {
    /// Asks the user to prove that the address is theirs. Offer the link, the code
    /// or both, and say to ignore the email if they did not register.
    VerifyEmail {
        /// For a link to a page of yours with a confirm button, which passes it to
        /// [`verify_email`](crate::Accounts::verify_email). Works for 24 hours.
        ///
        /// Don't confirm when the page is only opened: mail scanners do that too.
        token: String,
        /// Six digits to type in, for
        /// [`verify_email_code`](crate::Accounts::verify_email_code). Works for 10
        /// minutes.
        code: String,
    },
    /// Someone registered with the email of an existing account. Suggest to log in,
    /// and say to ignore the email if it was someone else.
    ///
    /// Sent instead of an error, which would tell strangers who has an account.
    AlreadyRegistered,
}

/// Why an email could not be sent.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct MailError(pub String);
