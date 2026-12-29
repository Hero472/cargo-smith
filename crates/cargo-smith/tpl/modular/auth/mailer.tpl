//! Chooses what sends the emails. What they say is in `emails.rs`.

use cargo_smith::{
    AppError, AppMailer, Config, MicrosoftSender, MicrosoftSettings, PrintEmails, SendEmail,
    SmtpSender, SmtpSettings,
};

use super::emails::{AppEmails, theme};

/// The server creates one when it starts, and shares it with all routes.
pub fn mailer() -> Result<AppMailer, AppError> {
    let app_url = Config::get_or("APP_URL", "http://localhost:3000");
    Ok(AppMailer::new(theme(), &app_url, sender(&app_url)?)?.with_emails(AppEmails)?)
}

/// What sends the emails, chosen by the settings in `.env`.
fn sender(app_url: &str) -> Result<Box<dyn SendEmail>, AppError> {
    let get = |key: &str| Config::get_or(key, "");
    let any = |keys: [&str; 3]| keys.iter().any(|key| !get(key).is_empty());
    let smtp = any(["SMTP_HOST", "SMTP_USERNAME", "SMTP_PASSWORD"]);
    let microsoft = any([
        "MICROSOFT_TENANT_ID",
        "MICROSOFT_CLIENT_ID",
        "MICROSOFT_CLIENT_SECRET",
    ]);
    let problem = |text: &str| AppError::Internal(text.to_string());

    let local = ["://localhost", "://127.0.0.1"];
    if (smtp || microsoft) && local.iter().any(|host| app_url.contains(host)) {
        eprintln!(
            "Warning: links in emails go to {app_url}, which only opens on this computer. \
             Set APP_URL in .env"
        );
    }

    match (smtp, microsoft) {
        (true, true) => Err(problem("set only SMTP_... or MICROSOFT_..., not both")),
        (true, false) => {
            let port = Config::get_or("SMTP_PORT", "587");
            let port = port.parse();
            Ok(Box::new(SmtpSender::new(SmtpSettings {
                host: &get("SMTP_HOST"),
                port: port.map_err(|_| problem("SMTP_PORT is not a port"))?,
                username: &get("SMTP_USERNAME"),
                password: &get("SMTP_PASSWORD"),
                sender: &get("MAIL_FROM"),
            })?))
        }
        (false, true) => Ok(Box::new(MicrosoftSender::new(MicrosoftSettings {
            tenant_id: &get("MICROSOFT_TENANT_ID"),
            client_id: &get("MICROSOFT_CLIENT_ID"),
            client_secret: &get("MICROSOFT_CLIENT_SECRET"),
            sender: &get("MAIL_FROM"),
        })?)),
        (false, false) => {
            eprintln!("Warning: emails are only printed. Set SMTP_... or MICROSOFT_... in .env");
            Ok(Box::new(PrintEmails))
        }
    }
}
