//! Groups of users, in which each has a role that only counts there.

mod in_team;
pub mod member;
mod team_roles;
#[allow(clippy::module_inception)]
pub mod teams;

pub use in_team::InTeam;
pub use member::Member;
pub(crate) use teams::TeamSettings;
pub use teams::Teams;
