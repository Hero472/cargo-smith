use cargo_smith::{Config, Email, MailError, Mailer, Message, async_trait};

/// Prints emails instead of sending them.
///
/// TODO: replace this before going to production. Send `text(&email)` with SMTP or
/// an email service, and never log it: the links and codes in it are secret.
pub struct ConsoleMailer;

#[async_trait]
impl Mailer for ConsoleMailer {
    async fn send(&self, email: Email) -> Result<(), MailError> {
        println!("--- Email to {} ---\n{}\n---", email.to, text(&email)?);
        Ok(())
    }
}

fn text(email: &Email) -> Result<String, MailError> {
    let app_url = Config::get_or("APP_URL", "http://localhost:3000");
    let name = email.username.as_deref().unwrap_or("there");
    match &email.message {
        Message::VerifyEmail { token, code } => Ok(format!(
            "Hi {name}, confirm your email with this link:\n\
             {app_url}/verify-email?token={token}\n\
             or this code: {code}\n\
             If you did not register, ignore this email."
        )),
        Message::AlreadyRegistered => Ok(format!(
            "Hi {name}, someone tried to register with your email, but you already have\n\
             an account. If it was you, log in at {app_url}\n\
             or choose a new password there. If not, ignore this email."
        )),
        Message::ResetPassword { token } => Ok(format!(
            "Hi {name}, choose a new password with this link:\n\
             {app_url}/reset-password?token={token}\n\
             If you did not ask for this, ignore this email."
        )),
        Message::Invited { token } => Ok(format!(
            "Hi {name}, you are invited. Choose your password with this link:\n\
             {app_url}/invitation?token={token}"
        )),
        Message::PasswordChanged => Ok(format!(
            "Hi {name}, your password was changed.\n\
             If it was not you, choose a new one now at {app_url}"
        )),
        Message::ProviderConnected { provider } => Ok(format!(
            "Hi {name}, you can now also log in with {}.\n\
             If it was not you, choose a new password now at {app_url}",
            provider.as_str()
        )),
        Message::TwoFactorEnabled => Ok(format!(
            "Hi {name}, your logins now also need a code from your phone.\n\
             If it was not you, contact us."
        )),
        Message::TwoFactorDisabled => Ok(format!(
            "Hi {name}, your logins do not need a code from your phone any more.\n\
             If it was not you, change your password now at {app_url} and turn it on again."
        )),
        _ => Err(MailError("no text for this message".to_string())),
    }
}
