//! What sends an email that is already written.

use std::sync::Arc;

use async_trait::async_trait;

use crate::{EmailContent, MailError};

/// A service that sends emails. `SmtpSender` (feature `smtp`) and `MicrosoftSender` (feature
/// `microsoft`) are ready. Implement it for any other.
#[async_trait]
pub trait SendEmail: Send + Sync + 'static {
    async fn send(&self, to: &str, email: &EmailContent) -> Result<(), MailError>;
}

/// For a service that is chosen when the app starts.
#[async_trait]
impl<T: SendEmail + ?Sized> SendEmail for Box<T> {
    async fn send(&self, to: &str, email: &EmailContent) -> Result<(), MailError> {
        (**self).send(to, email).await
    }
}

/// For a service that other parts of the app use too.
#[async_trait]
impl<T: SendEmail + ?Sized> SendEmail for Arc<T> {
    async fn send(&self, to: &str, email: &EmailContent) -> Result<(), MailError> {
        (**self).send(to, email).await
    }
}

/// Prints emails instead of sending them, to try an app out.
///
/// Never use it in production: whoever reads the log could use the links and codes.
#[derive(Debug, Clone, Copy, Default)]
pub struct PrintEmails;

#[async_trait]
impl SendEmail for PrintEmails {
    async fn send(&self, to: &str, email: &EmailContent) -> Result<(), MailError> {
        let EmailContent {
            subject,
            text,
            files,
            ..
        } = email;
        let attached = files.iter().filter(|file| !file.in_html);
        let attached: String = attached
            .map(|file| format!("\nAttached: {}", file.name))
            .collect();
        println!("--- Email to {to} ---\nSubject: {subject}\n\n{text}{attached}\n---");
        Ok(())
    }
}
