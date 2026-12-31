//! Groups of users, in which each has a role that only counts there.

mod in_team;
pub mod member;
pub mod service;
mod team_roles;

pub use in_team::InTeam;
pub use member::Member;
pub(crate) use service::TeamSettings;
pub use service::Teams;
