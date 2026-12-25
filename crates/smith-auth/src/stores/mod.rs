//! Where users and logins are kept. Implement the traits for your database.

pub mod memory;
mod memory_teams;
pub mod session_store;
pub mod team_store;
pub mod types;
pub mod user_store;
pub mod verification_store;

pub use memory::{MemorySessions, MemoryUsers, MemoryVerifications};
pub use memory_teams::MemoryTeams;
pub use session_store::SessionStore;
pub use team_store::TeamStore;
pub use types::{NewTeam, Team, TeamChange, TeamMember};
pub use types::{NewUser, Purpose, Session, StoreError, UserChange, UserRecord, Verification};
pub use user_store::UserStore;
pub use verification_store::VerificationStore;
