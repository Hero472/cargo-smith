//! All stores for PostgreSQL, SQLite and Turso.
//!
//! The SQL is the same for the three. Only [`database`] knows which one it is.

mod database;
mod identities;
mod sessions;
mod store;
mod teams;
#[cfg(feature = "turso")]
mod turso;
mod two_factor;
mod users;
mod values;
mod verifications;

pub use store::SqlStore;
