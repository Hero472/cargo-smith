//! Who may do what.

pub mod permission;
pub mod role;
mod role_set;

pub use permission::Permission;
pub use role::Role;
pub(crate) use role_set::{RoleSet, is_admin};
