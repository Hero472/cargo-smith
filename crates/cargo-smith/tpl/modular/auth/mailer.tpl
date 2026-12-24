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
    let name = &email.username;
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
             If not, ignore this email."
        )),
        _ => Err(MailError("no text for this message".to_string())),
    }
}
