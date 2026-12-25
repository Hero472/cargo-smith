use serde::Serialize;

use crate::{AuthError, Permission, Role};

/// A user in one team, and what they can do there. From [`Teams::member`](crate::Teams::member).
///
/// It has nothing to do with their role in the app: an administrator of the app has no
/// permissions here without being a member, and a leader has none outside.
///
/// Serializes as `{"team_id", "user_id", "role", "permissions"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Member {
    pub team_id: String,
    pub user_id: String,
    pub role: String,
    /// What their role can do. Empty for leaders, who can do everything, so ask with
    /// [`can`](Self::can).
    pub permissions: Vec<String>,
}

impl Member {
    /// Whether they have a permission in this team. Leaders have all of them.
    pub fn can(&self, permission: Permission) -> bool {
        self.is_leader() || self.permissions.iter().any(|p| p == permission.as_str())
    }

    /// Stops the request with a 403 if they lack a permission in this team.
    ///
    /// # Errors
    /// [`AuthError::Forbidden`].
    pub fn require(&self, permission: Permission) -> Result<(), AuthError> {
        if self.can(permission) {
            Ok(())
        } else {
            Err(AuthError::missing(permission))
        }
    }

    /// Whether they have exactly this role. Prefer [`can`](Self::can).
    pub fn has_role(&self, role: Role) -> bool {
        self.role == role.as_str()
    }

    pub fn is_leader(&self) -> bool {
        self.has_role(Role::LEADER)
    }
}
