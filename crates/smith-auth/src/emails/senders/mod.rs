//! What sends an email that is already written.

pub mod memory;
#[cfg(feature = "microsoft")]
pub mod microsoft;
pub mod print;
#[cfg(feature = "smtp")]
pub mod smtp;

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
