use async_trait::async_trait;

use crate::{LoginDetails, ProviderKind};

/// Writes and sends emails. [`AppMailer`](crate::AppMailer) is ready to use, or
/// implement it to do all of it yourself.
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
    /// Who it is for, for example to look up their language.
    pub user_id: String,
    pub to: String,
    /// `None` for users without one.
    pub username: Option<String>,
    pub message: Message,
}

/// What an [`Email`] is about.
#[derive(Clone)]
#[non_exhaustive]
pub enum Message {
    /// Asks the user to prove that the address is theirs. Offer the link, the code
    /// or both, and say to ignore the email if they did not register.
    VerifyEmail {
        /// For a link to a page of yours that asks for the password and passes both
        /// to [`verify_email`](crate::Accounts::verify_email). Works for 24
        /// hours. All of these can be [changed](crate::Times).
        token: String,
        /// Six digits to type in, for
        /// [`verify_email_code`](crate::Accounts::verify_email_code). Works for 10
        /// minutes.
        code: String,
    },
    /// Lets the user choose a new password. Say to ignore the email if they did not
    /// ask for it.
    ResetPassword {
        /// For a link to a page of yours that asks for a new password and passes both
        /// to [`reset_password`](crate::Accounts::reset_password). Works for an hour.
        token: String,
    },
    /// Someone gave the user an account. Say who you are, since they did not ask for it.
    Invited {
        /// For a link to a page of yours that asks for a password and passes both to
        /// [`accept_invitation`](crate::Accounts::accept_invitation). Works for 7 days.
        token: String,
    },
    /// The password was changed. Say what to do if it was someone else: reset it.
    PasswordChanged,
    /// The user can now log in with a provider too. Say what to do if it was someone
    /// else: reset the password, which disconnects all providers.
    ProviderConnected { provider: ProviderKind },
    /// Logins now need a code from an app too. Say what to do if it was someone else: contact
    /// you, since resetting the password does not turn it off.
    TwoFactorEnabled,
    /// Logins do not need a code any more. Say what to do if it was someone else: change the
    /// password and turn it on again.
    TwoFactorDisabled,
    /// Someone logged in. Say what to do if it was someone else: reset the password, which
    /// logs out every device. Not sent if
    /// [`login_emails`](crate::AccountsConfig::login_emails) is off.
    NewLogin(LoginDetails),
    /// Someone registered with the email of an existing account. Suggest to log in
    /// or to reset the password, and say to ignore the email if it was someone else.
    ///
    /// Sent instead of an error, which would tell strangers who has an account.
    AlreadyRegistered,
}

/// Why an email could not be sent.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
#[non_exhaustive]
pub struct MailError {
    /// For your log. It can name your email service, so do not show it to users.
    pub message: String,
    /// Whether the same email can work later, for example because the service was not
    /// reachable. Otherwise something has to change first, such as the address or a password.
    pub temporary: bool,
}

impl MailError {
    /// An error that stays until something changes.
    pub fn permanent(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            temporary: false,
        }
    }

    /// An error that can be gone the next time.
    pub fn temporary(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            temporary: true,
        }
    }
}
