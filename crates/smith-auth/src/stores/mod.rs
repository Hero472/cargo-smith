//! Where users and logins are kept. Implement the traits for your database.

pub mod memory;
#[cfg(any(feature = "postgres", feature = "sqlite", feature = "turso"))]
mod sql;
pub mod traits;
pub mod types;

#[cfg(test)]
mod tests;

pub use memory::{MemoryIdentities, MemorySessions, MemoryTeams};
pub use memory::{MemoryTwoFactor, MemoryUsers, MemoryVerifications};
#[cfg(any(feature = "postgres", feature = "sqlite", feature = "turso"))]
pub use sql::SqlStore;
pub use traits::identity::IdentityStore;
pub use traits::session::SessionStore;
pub use traits::team::TeamStore;
pub use traits::two_factor::TwoFactorStore;
pub use traits::user::UserStore;
pub use traits::verification::VerificationStore;
pub use types::{Identity, LoginAttempt};
pub use types::{NewTeam, Team, TeamChange, TeamMember};
pub use types::{NewUser, Purpose, Session, StoreError, UserChange, UserRecord, Verification};
pub use types::{PendingLogin, TwoFactor};
