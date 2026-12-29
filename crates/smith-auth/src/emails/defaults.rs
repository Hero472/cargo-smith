//! The emails about accounts, and how to change them.

use std::time::SystemTime;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use super::builder::EmailBuilder;

/// Who an email is for, and which app it is from.
#[derive(Clone)]
#[non_exhaustive]
pub struct Recipient {
    pub user_id: String,
    /// `None` for users without one.
    pub username: Option<String>,
    pub address: String,
    /// What [`Emails::language`] found, such as `es`.
    pub language: Option<String>,
    /// From the [`Theme`](crate::Theme).
    pub app_name: String,
    /// The address of your pages, such as `https://example.com`.
    pub app_url: String,
}

impl Recipient {
    /// The username, or something else to call users without one: `to.name_or("there")`.
    pub fn name_or<'a>(&'a self, other: &'a str) -> &'a str {
        self.username.as_deref().unwrap_or(other)
    }
}

/// A login that [`Message::NewLogin`](crate::Message::NewLogin) tells about.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LoginDetails {
    pub at: SystemTime,
}

impl LoginDetails {
    pub fn new(at: SystemTime) -> Self {
        Self { at }
    }

    /// When it was, such as `28 December 2026 at 18:40 UTC`.
    pub fn time(&self) -> String {
        let at = DateTime::<Utc>::from(self.at);
        at.format("%-d %B %Y at %H:%M UTC").to_string()
    }
}

/// The emails that [`Accounts`](crate::Accounts) sends. All have a default. Write the ones that
/// you want to change, and pass it to [`AppMailer::with_emails`](crate::AppMailer::with_emails).
///
/// ```
/// use smith_auth::{EmailBuilder, Emails, Recipient};
///
/// struct MyEmails;
///
/// impl Emails for MyEmails {
///     fn reset_password(&self, to: &Recipient, link: &str) -> EmailBuilder {
///         EmailBuilder::new("Your new password")
///             .text(format!("Hello {}!", to.name_or("friend")))
///             .button("Choose it", link)
///     }
/// }
/// ```
#[async_trait]
pub trait Emails: Send + Sync + 'static {
    /// The language of a user, such as `es`, for example from your database. The other
    /// functions get it in [`Recipient::language`]. Write `#[async_trait]` above your `impl` to
    /// change this one.
    async fn language(&self, _user_id: &str) -> Option<String> {
        None
    }

    /// Asks the user to prove that the address is theirs. Needs the link, the code or both.
    fn verify_email(&self, to: &Recipient, link: &str, code: &str) -> EmailBuilder {
        EmailBuilder::new("Confirm your email")
            .text(format!("Hi {}, confirm your email:", to.name_or("there")))
            .button("Confirm my email", link)
            .text("Or type in this code:")
            .code(code)
            .note("If you did not register, ignore this email.")
    }

    /// Someone registered with the email of an existing account.
    fn already_registered(&self, to: &Recipient) -> EmailBuilder {
        EmailBuilder::new("You already have an account")
            .text(format!(
                "Hi {}, someone tried to register with your email, but you already have an account.",
                to.name_or("there")
            ))
            .text("If it was you, log in, or choose a new password there:")
            .button("Log in", &to.app_url)
            .note("If it was not you, ignore this email.")
    }

    /// Lets the user choose a new password. Needs the link.
    fn reset_password(&self, to: &Recipient, link: &str) -> EmailBuilder {
        EmailBuilder::new("Choose a new password")
            .text(format!(
                "Hi {}, choose a new password:",
                to.name_or("there")
            ))
            .button("Choose a new password", link)
            .note("If you did not ask for this, ignore this email.")
    }

    /// Someone gave the user an account. Needs the link.
    fn invited(&self, to: &Recipient, link: &str) -> EmailBuilder {
        EmailBuilder::new(format!("You are invited to {}", to.app_name))
            .text(format!(
                "Hi {}, you are invited to {}.",
                to.name_or("there"),
                to.app_name
            ))
            .button("Choose my password", link)
    }

    fn password_changed(&self, to: &Recipient) -> EmailBuilder {
        EmailBuilder::new("Your password was changed")
            .text(format!(
                "Hi {}, your password was changed.",
                to.name_or("there")
            ))
            .text("If it was not you, choose a new one now:")
            .button(format!("Open {}", to.app_name), &to.app_url)
    }

    /// The user can now log in with a provider too, such as `google`.
    fn provider_connected(&self, to: &Recipient, provider: &str) -> EmailBuilder {
        EmailBuilder::new("A new way to log in to your account")
            .text(format!(
                "Hi {}, you can now also log in with {provider}.",
                to.name_or("there")
            ))
            .text("If it was not you, choose a new password now:")
            .button(format!("Open {}", to.app_name), &to.app_url)
    }

    fn two_factor_enabled(&self, to: &Recipient) -> EmailBuilder {
        EmailBuilder::new("Two-factor login is on")
            .text(format!(
                "Hi {}, your logins now also need a code from your phone.",
                to.name_or("there")
            ))
            .text("If it was not you, contact us.")
    }

    fn two_factor_disabled(&self, to: &Recipient) -> EmailBuilder {
        EmailBuilder::new("Two-factor login is off")
            .text(format!(
                "Hi {}, your logins do not need a code from your phone any more.",
                to.name_or("there")
            ))
            .text("If it was not you, change your password now and turn it on again:")
            .button(format!("Open {}", to.app_name), &to.app_url)
    }

    fn new_login(&self, to: &Recipient, login: &LoginDetails) -> EmailBuilder {
        EmailBuilder::new("New login to your account")
            .text(format!(
                "Hi {}, there was a new login to your account on {}.",
                to.name_or("there"),
                login.time()
            ))
            .text(
                "If it was you, ignore this email. If not, choose a new password now. That logs \
                 out every device.",
            )
            .button(format!("Open {}", to.app_name), &to.app_url)
    }
}

/// The emails that you get without changing anything.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultEmails;

impl Emails for DefaultEmails {}
