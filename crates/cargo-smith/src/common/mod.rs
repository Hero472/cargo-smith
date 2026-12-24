//! Shared utilities: errors, middleware, extractors, and responses.

pub mod extractors;
pub mod middleware;

pub mod errors;
pub mod response;

pub use smith_auth::common::{guards, roles};
