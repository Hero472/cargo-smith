//! Writes emails in Rust, with a look that you choose, and sends them.

pub mod builder;
pub mod content;
pub mod defaults;
mod html;
pub mod image;
pub mod mailer;
pub mod memory;
#[cfg(feature = "microsoft")]
pub mod microsoft;
pub mod send;
#[cfg(feature = "smtp")]
pub mod smtp;
pub mod theme;
