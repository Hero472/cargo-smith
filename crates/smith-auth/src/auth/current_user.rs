use serde::Serialize;
use serde_json::Value;

use crate::{Claims, Role, UserRecord};

/// The authenticated user of a request, however they logged in.
///
/// [`JwtMiddleware`](crate::JwtMiddleware) and
/// [`SessionMiddleware`](crate::SessionMiddleware) store one in the request
/// extensions, where the role guards read it. Custom middleware can do the same.
///
/// Serializes as `{"id", "username", "role"}`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CurrentUser {
    pub id: String,
    /// `None` for users without one, and if the token carried none.
    pub username: Option<String>,
    pub role: Option<String>,
    /// The login this request belongs to, accepted by
    /// [`Accounts::logout`](crate::Accounts::logout). `None` for stateless tokens.
    #[serde(skip)]
    pub session_id: Option<String>,
    /// All custom claims of the token. For what your [`TokenData`](crate::TokenData)
    /// added, use [`read_data`](Self::read_data).
    #[serde(skip)]
    pub data: Value,
}

impl CurrentUser {
    /// Where `data` holds the app's own data, apart from the username and role.
    pub(crate) const APP_DATA: &str = "app";

    /// Returns `true` if the user has the given role.
    pub fn has_role(&self, role: Role) -> bool {
        self.has_role_str(role.as_str())
    }

    /// Like [`has_role`](Self::has_role), for roles only known at runtime.
    pub fn has_role_str(&self, role: &str) -> bool {
        self.role.as_deref() == Some(role)
    }

    /// Convenience check for the `admin` role.
    pub fn is_admin(&self) -> bool {
        self.has_role(Role::ADMIN)
    }

    /// Convenience check for the `user` role.
    pub fn is_user(&self) -> bool {
        self.has_role(Role::USER)
    }

    /// Convenience check for the `guest` role.
    pub fn is_guest(&self) -> bool {
        self.has_role(Role::GUEST)
    }
}

impl From<UserRecord> for CurrentUser {
    fn from(user: UserRecord) -> Self {
        Self {
            id: user.id,
            username: user.username,
            role: Some(user.role),
            session_id: None,
            data: Value::Null,
        }
    }
}

impl From<Claims> for CurrentUser {
    fn from(claims: Claims) -> Self {
        let text = |key| claims.data.get(key)?.as_str().map(str::to_string);
        Self {
            username: text("username"),
            role: text("role"),
            id: claims.sub,
            session_id: claims.sid,
            data: claims.data,
        }
    }
}
