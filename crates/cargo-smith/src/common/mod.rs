//! Shared web utilities: errors, responses, extractors and request logging.

pub mod errors;
pub mod extractors;
pub mod interceptor;
pub mod response;

pub use smith_auth::{guards, roles};
