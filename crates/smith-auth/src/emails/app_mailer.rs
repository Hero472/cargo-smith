//! The [`Mailer`] that is ready to use.

use std::sync::Arc;
use std::time::SystemTime;

use async_trait::async_trait;

use super::builder::EmailBuilder;
use super::content::EmailContent;
use super::defaults::{DefaultEmails, Emails, LoginDetails, Recipient};
use super::html::{WEB, check_link};
use super::senders::SendEmail;
use super::theme::Theme;
use crate::{AuthError, Email, MailError, Mailer, Message, ProviderKind};

/// Your pages that the links in emails open, below the address of your app. Each gets
/// `?token=...` at the end.
#[derive(Debug, Clone)]
pub struct Pages {
    pub verify_email: String,
    pub reset_password: String,
    pub invitation: String,
}

impl Default for Pages {
    /// `/verify-email`, `/reset-password` and `/invitation`.
    fn default() -> Self {
        Self {
            verify_email: "/verify-email".into(),
            reset_password: "/reset-password".into(),
            invitation: "/invitation".into(),
        }
    }
}

/// A [`Mailer`] that writes [`Emails`] with a [`Theme`] and sends them with any service.
///
/// ```
/// use smith_auth::{AppMailer, EmailBuilder, PrintEmails, Theme};
///
/// # async fn example() -> Result<(), Box<dyn std::error::Error>> {
/// let mailer = AppMailer::new(Theme::new("My App"), "http://localhost:3000", PrintEmails)?;
///
/// // It also sends emails of your own
/// let welcome = EmailBuilder::new("Welcome").text("Hi Ana, good to have you here!");
/// mailer.send_to("ana@example.com", &welcome).await?;
/// # Ok(())
/// # }
/// ```
///
/// Create one when the app starts and clone it, which is cheap: a new one connects to your
/// service again.
#[derive(Clone)]
pub struct AppMailer {
    theme: Arc<Theme>,
    app_url: Arc<str>,
    pages: Arc<Pages>,
    emails: Arc<dyn Emails>,
    sender: Arc<dyn SendEmail>,
}

impl AppMailer {
    /// Sends the default emails. `app_url` is the address of your pages, such as
    /// `https://example.com`.
    ///
    /// Fails with [`AuthError::Setup`] if the address or something in the theme is wrong.
    pub fn new(theme: Theme, app_url: &str, sender: impl SendEmail) -> Result<Self, AuthError> {
        check_link("the address of the app", app_url, &WEB)
            .map_err(|err| AuthError::setup(err.to_string()))?;
        Self {
            theme: Arc::new(theme),
            app_url: app_url.trim_end_matches('/').into(),
            pages: Arc::default(),
            emails: Arc::new(DefaultEmails),
            sender: Arc::new(sender),
        }
        .checked()
    }

    /// Changes the emails about accounts.
    ///
    /// Writes each of them once, and fails if one would not work, for example because a
    /// password reset has no link. So you find out when the app starts, and not when a user
    /// needs it.
    pub fn with_emails(mut self, emails: impl Emails) -> Result<Self, AuthError> {
        self.emails = Arc::new(emails);
        self.checked()
    }

    /// Changes which pages the links open.
    pub fn with_pages(mut self, pages: Pages) -> Result<Self, AuthError> {
        self.pages = Arc::new(pages);
        self.checked()
    }

    /// Sends an email of your own. Waits until the service took it.
    pub async fn send_to(&self, address: &str, email: &EmailBuilder) -> Result<(), MailError> {
        self.send_content(address, &email.build(&self.theme)?).await
    }

    /// Sends an email that you wrote completely yourself, without the theme.
    pub async fn send_content(&self, address: &str, email: &EmailContent) -> Result<(), MailError> {
        self.sender.send(address, email).await
    }

    /// Writes an email about an account without sending it.
    pub async fn write(&self, email: &Email) -> Result<EmailContent, MailError> {
        let language = self.emails.language(&email.user_id).await;
        self.write_in(email, language)
    }

    fn write_in(&self, email: &Email, language: Option<String>) -> Result<EmailContent, MailError> {
        let to = &Recipient {
            user_id: email.user_id.clone(),
            username: email.username.clone(),
            address: email.to.clone(),
            language,
            app_name: self.theme.app_name.clone(),
            app_url: self.app_url.to_string(),
        };
        let (emails, pages) = (&self.emails, &self.pages);
        let builder = match &email.message {
            Message::VerifyEmail { token, code } => {
                emails.verify_email(to, &self.link(&pages.verify_email, token), code)
            }
            Message::ResetPassword { token } => {
                emails.reset_password(to, &self.link(&pages.reset_password, token))
            }
            Message::Invited { token } => emails.invited(to, &self.link(&pages.invitation, token)),
            Message::PasswordChanged => emails.password_changed(to),
            Message::ProviderConnected { provider } => {
                emails.provider_connected(to, provider.as_str())
            }
            Message::TwoFactorEnabled => emails.two_factor_enabled(to),
            Message::TwoFactorDisabled => emails.two_factor_disabled(to),
            Message::NewLogin(login) => emails.new_login(to, login),
            Message::AlreadyRegistered => emails.already_registered(to),
        };
        builder
            .or_language(to.language.as_deref())
            .build(&self.theme)
    }

    fn link(&self, page: &str, token: &str) -> String {
        let start = if page.contains('?') { '&' } else { '?' };
        let page = page.trim_start_matches('/');
        format!("{}/{page}{start}token={token}", self.app_url)
    }

    /// Whether all emails can be written and have what the user needs.
    fn checked(self) -> Result<Self, AuthError> {
        let token = || "example-token".to_string();
        let code = "123456".to_string();
        let provider = ProviderKind::Google;
        let login = LoginDetails::new(SystemTime::now());
        for (name, message, needed) in [
            (
                "verify_email",
                Message::VerifyEmail {
                    token: token(),
                    code,
                },
                &["example-token", "123456"][..],
            ),
            (
                "reset_password",
                Message::ResetPassword { token: token() },
                &["example-token"],
            ),
            (
                "invited",
                Message::Invited { token: token() },
                &["example-token"],
            ),
            ("password_changed", Message::PasswordChanged, &[]),
            (
                "provider_connected",
                Message::ProviderConnected { provider },
                &[],
            ),
            ("two_factor_enabled", Message::TwoFactorEnabled, &[]),
            ("two_factor_disabled", Message::TwoFactorDisabled, &[]),
            ("new_login", Message::NewLogin(login), &[]),
            ("already_registered", Message::AlreadyRegistered, &[]),
        ] {
            let email = Email {
                user_id: "example".into(),
                to: "example@example.com".into(),
                username: None,
                message,
            };
            let problem = |text| AuthError::setup(format!("the email `{name}`: {text}"));
            let written = self.write_in(&email, None);
            let written = written.map_err(|err| problem(err.to_string()))?;
            // Readers see only one of them.
            for part in [Some(&written.text), written.html.as_ref()]
                .into_iter()
                .flatten()
            {
                if !needed.is_empty() && !needed.iter().any(|secret| part.contains(secret)) {
                    let text = "the text and the HTML need the link, or the code if it has one";
                    return Err(problem(text.to_string()));
                }
            }
        }
        Ok(self)
    }
}

#[async_trait]
impl Mailer for AppMailer {
    async fn send(&self, email: Email) -> Result<(), MailError> {
        let content = self.write(&email).await?;
        self.sender.send(&email.to, &content).await
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{MemoryEmails, PrintEmails};

    fn mailer() -> AppMailer {
        AppMailer::new(Theme::new("My App"), "https://example.com/", PrintEmails).unwrap()
    }

    fn email(message: Message) -> Email {
        Email {
            user_id: "1".into(),
            to: "ana@example.com".into(),
            username: Some("ana".into()),
            message,
        }
    }

    #[actix_web::test]
    async fn writes_every_message() {
        let token = || "secret-token".to_string();
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_396_800);
        let code = "123456".to_string();
        let provider = ProviderKind::Google;
        let link = |page: &str| format!("https://example.com/{page}?token=secret-token");
        for (message, expected) in [
            (
                Message::VerifyEmail {
                    token: token(),
                    code,
                },
                link("verify-email"),
            ),
            (
                Message::ResetPassword { token: token() },
                link("reset-password"),
            ),
            (Message::Invited { token: token() }, link("invitation")),
            (Message::PasswordChanged, "changed".into()),
            (
                Message::ProviderConnected { provider },
                provider.as_str().into(),
            ),
            (Message::TwoFactorEnabled, "now also need a code".into()),
            (Message::TwoFactorDisabled, "do not need a code".into()),
            (
                Message::NewLogin(LoginDetails::new(at)),
                "27 December 2026 at 18:40 UTC".into(),
            ),
            (Message::AlreadyRegistered, "already have".into()),
        ] {
            let written = mailer().write(&email(message)).await.ok().unwrap();
            let html = written.html.unwrap();
            assert!(!written.subject.is_empty());
            for part in [&written.text, &html] {
                assert!(part.contains(&expected), "no {expected} in {part}");
                assert!(part.contains("Hi ana,"), "{part}");
            }
            assert!(html.contains("My App"));
        }
    }

    struct Spanish;

    #[async_trait]
    impl Emails for Spanish {
        async fn language(&self, user_id: &str) -> Option<String> {
            (user_id == "1").then(|| "es".to_string())
        }

        fn password_changed(&self, to: &Recipient) -> EmailBuilder {
            match to.language.as_deref() {
                Some("es") => EmailBuilder::new("Tu contraseña cambió").text("Hola"),
                _ => DefaultEmails.password_changed(to),
            }
        }
    }

    #[actix_web::test]
    async fn writes_in_the_language_of_the_user() {
        let mailer = mailer().with_emails(Spanish).unwrap();
        let mut email = email(Message::PasswordChanged);
        let written = mailer.write(&email).await.ok().unwrap();
        assert_eq!(written.subject, "Tu contraseña cambió");
        assert!(written.html.unwrap().contains("<html lang=\"es\">"));
        email.user_id = "2".into();
        let written = mailer.write(&email).await.ok().unwrap();
        assert_eq!(written.subject, "Your password was changed");
    }

    #[actix_web::test]
    async fn the_pages_can_be_others() {
        let pages = Pages {
            reset_password: "new?a=b".into(),
            ..Pages::default()
        };
        let mailer = mailer().with_pages(pages).unwrap();
        let token = "x".to_string();
        let email = email(Message::ResetPassword { token });
        let text = mailer.write(&email).await.ok().unwrap().text;
        assert!(
            text.contains("https://example.com/new?a=b&token=x"),
            "{text}"
        );
    }

    #[actix_web::test]
    async fn sends_default_and_own_emails() {
        let inbox = MemoryEmails::default();
        let theme = Theme::new("My App");
        let mailer = AppMailer::new(theme, "https://example.com", inbox.clone()).unwrap();

        mailer.send(email(Message::PasswordChanged)).await.unwrap();
        let own = EmailBuilder::new("Welcome").text("Hi Bob");
        mailer.send_to("bob@example.com", &own).await.unwrap();
        let plain = EmailContent::new("Plain", "Hi Eve");
        mailer
            .send_content("eve@example.com", &plain)
            .await
            .unwrap();

        let sent = inbox.sent();
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[0].to, "ana@example.com");
        assert!(sent[0].email.text.starts_with("Hi ana,"));
        assert_eq!(
            (&*sent[1].to, &*sent[1].email.text),
            ("bob@example.com", "Hi Bob")
        );
        assert!(sent[2].email.html.is_none());
    }

    #[test]
    fn finds_mistakes_when_the_app_starts() {
        struct NoLink;
        impl Emails for NoLink {
            fn reset_password(&self, _: &Recipient, _: &str) -> EmailBuilder {
                EmailBuilder::new("Hi").text("Good luck")
            }
        }
        /// Without the code, for those who see the text.
        struct OnlyHtml;
        impl Emails for OnlyHtml {
            fn verify_email(&self, _: &Recipient, _: &str, code: &str) -> EmailBuilder {
                EmailBuilder::new("Hi").html(format!("<b>{code}</b>"), "Your code")
            }
        }
        struct OnlyCode;
        impl Emails for OnlyCode {
            fn verify_email(&self, _: &Recipient, _: &str, code: &str) -> EmailBuilder {
                EmailBuilder::new("Hi").code(code)
            }
        }
        let problem =
            |result: Result<AppMailer, AuthError>| result.err().unwrap().into_setup_problem();
        assert!(problem(mailer().with_emails(NoLink)).contains("reset_password"));
        assert!(problem(mailer().with_emails(OnlyHtml)).contains("verify_email"));
        assert!(mailer().with_emails(OnlyCode).is_ok());

        let new = |theme, url| AppMailer::new(theme, url, PrintEmails);
        assert!(problem(new(Theme::new("x"), "example.com")).contains("address of the app"));
        let theme = Theme::new("x").color("orange");
        assert!(problem(new(theme, "https://example.com")).contains("orange"));
    }
}
