//! HTTP server configuration and startup.

pub mod config;
pub mod cors;
#[allow(clippy::module_inception)]
mod server;

pub use server::run;
