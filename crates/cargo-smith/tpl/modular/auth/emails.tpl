//! The look and the texts of all emails. Change them as you like.
//!
//! The blocks, such as `.button()` and `.image()`, are in the guide:
//! https://github.com/Hero472/cargo-smith/blob/main/crates/smith-auth/docs/emails.md

use cargo_smith::{Config, EmailBuilder, Emails, LoginDetails, Recipient, Theme};

/// Logo, colors, font and footer.
pub fn theme() -> Theme {
    Theme::new(Config::get_or("APP_NAME", "{{name}}"))
        // .logo(Image::link("https://example.com/logo.png", "{{name}}").width(120))
        // .footer("{{name}}, 12 Main Street")
        .color("#18181b")
        .background("#f4f4f5")
}

/// What the emails about accounts say. An email that you delete here gets its default back.
///
/// For one of your own, write a function that returns an `EmailBuilder`. Then add
/// `mailer: web::Data<AppMailer>` to a handler, and call `mailer.send_to(address, &email)`.
pub struct AppEmails;

fn name(to: &Recipient) -> &str {
    to.name_or("there")
}

impl Emails for AppEmails {
    fn verify_email(&self, to: &Recipient, link: &str, code: &str) -> EmailBuilder {
        EmailBuilder::new("Confirm your email")
            .text(format!("Hi {}, confirm your email:", name(to)))
            .button("Confirm my email", link)
            .text("Or type in this code:")
            .code(code)
            .note("If you did not register, ignore this email.")
    }

    fn already_registered(&self, to: &Recipient) -> EmailBuilder {
        EmailBuilder::new("You already have an account")
            .text(format!(
                "Hi {}, someone tried to register with your email, but you already have an account.",
                name(to)
            ))
            .text("If it was you, log in, or choose a new password there:")
            .button("Log in", &to.app_url)
            .note("If it was not you, ignore this email.")
    }

    fn reset_password(&self, to: &Recipient, link: &str) -> EmailBuilder {
        EmailBuilder::new("Choose a new password")
            .text(format!("Hi {}, choose a new password:", name(to)))
            .button("Choose a new password", link)
            .note("If you did not ask for this, ignore this email.")
    }

    fn invited(&self, to: &Recipient, link: &str) -> EmailBuilder {
        EmailBuilder::new(format!("You are invited to {}", to.app_name))
            .text(format!("Hi {}, you are invited to {}.", name(to), to.app_name))
            .button("Choose my password", link)
    }

    fn password_changed(&self, to: &Recipient) -> EmailBuilder {
        EmailBuilder::new("Your password was changed")
            .text(format!("Hi {}, your password was changed.", name(to)))
            .text("If it was not you, choose a new one now:")
            .button(format!("Open {}", to.app_name), &to.app_url)
    }

    fn provider_connected(&self, to: &Recipient, provider: &str) -> EmailBuilder {
        EmailBuilder::new("A new way to log in to your account")
            .text(format!("Hi {}, you can now also log in with {provider}.", name(to)))
            .text("If it was not you, choose a new password now:")
            .button(format!("Open {}", to.app_name), &to.app_url)
    }

    fn two_factor_enabled(&self, to: &Recipient) -> EmailBuilder {
        EmailBuilder::new("Two-factor login is on")
            .text(format!(
                "Hi {}, your logins now also need a code from your phone.",
                name(to)
            ))
            .text("If it was not you, contact us.")
    }

    fn two_factor_disabled(&self, to: &Recipient) -> EmailBuilder {
        EmailBuilder::new("Two-factor login is off")
            .text(format!(
                "Hi {}, your logins do not need a code from your phone any more.",
                name(to)
            ))
            .text("If it was not you, change your password now and turn it on again:")
            .button(format!("Open {}", to.app_name), &to.app_url)
    }

    fn new_login(&self, to: &Recipient, login: &LoginDetails) -> EmailBuilder {
        EmailBuilder::new("New login to your account")
            .text(format!(
                "Hi {}, there was a new login to your account on {}.",
                name(to),
                login.time()
            ))
            .text(
                "If it was you, ignore this email. If not, choose a new password now. That logs \
                 out every device.",
            )
            .button(format!("Open {}", to.app_name), &to.app_url)
    }
}
