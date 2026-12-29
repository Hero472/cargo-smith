//! Keeps emails instead of sending them, for tests.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use actix_web::rt::time::sleep;
use async_trait::async_trait;

use crate::common::lock;
use crate::{EmailContent, MailError, SendEmail};

/// Keeps emails in memory instead of sending them, for the tests of your app. Clones share
/// the same emails.
///
/// ```
/// use smith_auth::{AppMailer, EmailBuilder, MemoryEmails, Theme};
///
/// # async fn example() -> Result<(), Box<dyn std::error::Error>> {
/// let inbox = MemoryEmails::default();
/// let mailer = AppMailer::new(Theme::new("My App"), "https://example.com", inbox.clone())?;
///
/// mailer.send_to("ana@example.com", &EmailBuilder::new("Welcome")).await?;
///
/// assert_eq!(inbox.sent()[0].email.subject, "Welcome");
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Default)]
pub struct MemoryEmails(Arc<Mutex<Vec<SentEmail>>>);

/// An email that [`MemoryEmails`] kept.
#[derive(Clone)]
#[non_exhaustive]
pub struct SentEmail {
    pub to: String,
    pub email: EmailContent,
}

impl MemoryEmails {
    /// All emails until now.
    pub fn sent(&self) -> Vec<SentEmail> {
        lock(&self.0).clone()
    }

    /// Waits until there are `count` emails, and returns all. Most emails about accounts are
    /// sent in the background, so they are not there yet when a request ends.
    ///
    /// # Panics
    ///
    /// After 10 seconds without them.
    pub async fn wait_for(&self, count: usize) -> Vec<SentEmail> {
        for _ in 0..1000 {
            let sent = self.sent();
            if sent.len() >= count {
                return sent;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("only {} of {count} emails were sent", self.sent().len());
    }
}

#[async_trait]
impl SendEmail for MemoryEmails {
    async fn send(&self, to: &str, email: &EmailContent) -> Result<(), MailError> {
        lock(&self.0).push(SentEmail {
            to: to.to_string(),
            email: email.clone(),
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[actix_web::test]
    async fn waits_for_emails_from_the_background() {
        let inbox = MemoryEmails::default();
        let sender = inbox.clone();
        actix_web::rt::spawn(async move {
            sleep(Duration::from_millis(30)).await;
            sender
                .send("ana@example.com", &EmailContent::new("Hi", ""))
                .await
        });
        assert!(inbox.sent().is_empty());
        assert_eq!(inbox.wait_for(1).await[0].to, "ana@example.com");
    }
}
