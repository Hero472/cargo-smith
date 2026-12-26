//! Where users and logins are kept. Implement the traits for your database.

pub mod identity_store;
pub mod memory;
mod memory_identities;
mod memory_teams;
mod memory_two_factor;
pub mod session_store;
#[cfg(any(feature = "postgres", feature = "sqlite", feature = "turso"))]
mod sql;
pub mod team_store;
pub mod two_factor_store;
pub mod types;
pub mod user_store;
pub mod verification_store;

#[cfg(test)]
mod tests;

pub use identity_store::IdentityStore;
pub use memory::{MemorySessions, MemoryUsers, MemoryVerifications};
pub use memory_identities::MemoryIdentities;
pub use memory_teams::MemoryTeams;
pub use memory_two_factor::MemoryTwoFactor;
pub use session_store::SessionStore;
#[cfg(any(feature = "postgres", feature = "sqlite", feature = "turso"))]
pub use sql::SqlStore;
pub use team_store::TeamStore;
pub use two_factor_store::TwoFactorStore;
pub use types::{Identity, LoginAttempt};
pub use types::{NewTeam, Team, TeamChange, TeamMember};
pub use types::{NewUser, Purpose, Session, StoreError, UserChange, UserRecord, Verification};
pub use types::{PendingLogin, TwoFactor};
pub use user_store::UserStore;
pub use verification_store::VerificationStore;
