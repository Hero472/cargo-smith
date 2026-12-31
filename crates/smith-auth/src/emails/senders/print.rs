use async_trait::async_trait;

use crate::{EmailContent, MailError, SendEmail};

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
