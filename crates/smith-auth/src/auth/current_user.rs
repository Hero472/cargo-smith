use std::future::{Ready, ready};

use actix_web::{FromRequest, HttpMessage, HttpRequest, dev::Payload};
use serde::Serialize;
use serde_json::Value;

use crate::roles::is_admin;
use crate::{AuthError, Claims, Permission, Role};

/// The user who made a request, however they logged in.
///
/// Take it as a handler parameter. Without a login, the answer is 401:
///
/// ```
/// use smith_auth::{AuthError, CurrentUser, Permission};
///
/// const EDIT_POSTS: Permission = Permission::new("edit_posts");
///
/// async fn edit_post(user: CurrentUser) -> Result<String, AuthError> {
///     user.require(EDIT_POSTS)?; // or answer 403
///     Ok(format!("edited by {}", user.id))
/// }
/// ```
///
/// The route needs [`JwtMiddleware`](crate::JwtMiddleware) or
/// [`SessionMiddleware`](crate::SessionMiddleware), which store it in the request
/// extensions. Your own middleware can do the same.
///
/// Serializes as `{"id", "username", "role", "permissions"}`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CurrentUser {
    pub id: String,
    /// `None` for users without one, and if the token carried none.
    pub username: Option<String>,
    pub role: Option<String>,
    /// What their role can do. Empty for admins, who can do everything, so ask with
    /// [`can`](Self::can).
    pub permissions: Vec<String>,
    /// The login this request belongs to, accepted by
    /// [`Accounts::logout`](crate::Accounts::logout). `None` for stateless tokens.
    #[serde(skip)]
    pub session_id: Option<String>,
    /// Whether they have an email that is not verified, so it may belong to someone else.
    /// With tokens, it is as of the last login or refresh.
    #[serde(skip)]
    pub email_unverified: bool,
    /// Whether their role [requires](crate::AccountsBuilder::require_two_factor_for) two-factor
    /// login, and they have not turned it on. Until then they have no permissions.
    #[serde(skip)]
    pub two_factor_needed: bool,
    /// Whether they still have to send what [`UserData`](crate::UserData) requires.
    #[serde(skip)]
    pub profile_needed: bool,
    /// All custom claims of the token. For what your [`TokenData`](crate::TokenData)
    /// added, use [`read_data`](Self::read_data).
    #[serde(skip)]
    pub data: Value,
}

impl CurrentUser {
    /// Where `data` holds the app's own data, apart from the username and role.
    pub(crate) const APP_DATA: &str = "app";
    /// The claim behind [`email_unverified`](Self::email_unverified), if it is true.
    pub(crate) const UNVERIFIED: &str = "email_unverified";

    /// The claims behind the fields of the same name, if they are true.
    pub(crate) const TWO_FACTOR_NEEDED: &str = "two_factor_needed";
    pub(crate) const PROFILE_NEEDED: &str = "profile_needed";

    /// Whether the user has a permission. Admins have all of them. Nobody has any while
    /// [`two_factor_needed`](Self::two_factor_needed) is set.
    pub fn can(&self, permission: Permission) -> bool {
        !self.two_factor_needed && self.has_permission(permission)
    }

    fn has_permission(&self, permission: Permission) -> bool {
        self.is_admin() || self.permissions.iter().any(|p| p == permission.as_str())
    }

    /// Stops the request with a 403 if the user lacks a permission.
    ///
    /// # Errors
    /// [`AuthError::Forbidden`], or [`AuthError::TwoFactorNeeded`] if that is all they lack.
    pub fn require(&self, permission: Permission) -> Result<(), AuthError> {
        if self.has_permission(permission) {
            self.require_two_factor()
        } else {
            Err(AuthError::missing(permission))
        }
    }

    /// Stops the request with a 403 if the user has not verified their email. Users without
    /// an email may continue.
    ///
    /// Not needed with [`AuthRoutes::login_required`](crate::AuthRoutes::login_required).
    ///
    /// # Errors
    /// [`AuthError::EmailNotVerified`].
    pub fn require_verified_email(&self) -> Result<(), AuthError> {
        if self.email_unverified {
            Err(AuthError::EmailNotVerified)
        } else {
            Ok(())
        }
    }

    /// Stops the request with a 403 if the user has to turn on two-factor login first.
    ///
    /// Not needed with [`AuthRoutes::login_required`](crate::AuthRoutes::login_required), or
    /// where you check a permission.
    ///
    /// # Errors
    /// [`AuthError::TwoFactorNeeded`].
    pub fn require_two_factor(&self) -> Result<(), AuthError> {
        if self.two_factor_needed {
            Err(AuthError::TwoFactorNeeded)
        } else {
            Ok(())
        }
    }

    /// Stops the request with a 403 if the user has to send their profile first.
    ///
    /// Not needed with [`AuthRoutes::login_required`](crate::AuthRoutes::login_required).
    ///
    /// # Errors
    /// [`AuthError::ProfileNeeded`].
    pub fn require_profile(&self) -> Result<(), AuthError> {
        if self.profile_needed {
            Err(AuthError::ProfileNeeded)
        } else {
            Ok(())
        }
    }

    /// Whether the user has exactly this role. Prefer [`can`](Self::can), which stays
    /// right when you add roles.
    pub fn has_role(&self, role: Role) -> bool {
        self.role.as_deref() == Some(role.as_str())
    }

    /// Whether the user is an admin or a super admin.
    pub fn is_admin(&self) -> bool {
        self.role.as_deref().is_some_and(is_admin)
    }
}

impl FromRequest for CurrentUser {
    type Error = AuthError;
    type Future = Ready<Result<Self, AuthError>>;

    fn from_request(req: &HttpRequest, _: &mut Payload) -> Self::Future {
        let user = req.extensions().get::<Self>().cloned();
        ready(user.ok_or(AuthError::Unauthorized("not logged in")))
    }
}

impl From<Claims> for CurrentUser {
    fn from(claims: Claims) -> Self {
        let text = |value: &Value| value.as_str().map(str::to_string);
        let permissions = claims.data["permissions"].as_array();
        Self {
            username: text(&claims.data["username"]),
            role: text(&claims.data["role"]),
            permissions: permissions.map_or_else(Vec::new, |p| p.iter().filter_map(text).collect()),
            email_unverified: claims.data[Self::UNVERIFIED] == true,
            two_factor_needed: claims.data[Self::TWO_FACTOR_NEEDED] == true,
            profile_needed: claims.data[Self::PROFILE_NEEDED] == true,
            id: claims.sub,
            session_id: claims.sid,
            data: claims.data,
        }
    }
}

#[cfg(test)]
mod tests {
    use actix_web::test::TestRequest;
    use chrono::Duration;
    use serde_json::json;

    use super::*;
    use crate::TokenType;

    const EDIT: Permission = Permission::new("edit");

    fn user(data: Value) -> CurrentUser {
        let id = "123".to_string();
        Claims::with_expiration(id, TokenType::Access, data, Duration::hours(1)).into()
    }

    #[test]
    fn comes_from_claims() {
        let ana = json!({ "username": "ana", "role": "editor", "permissions": ["edit"] });
        let ana = user(ana);
        assert!(ana.require(EDIT).is_ok());
        assert!(matches!(
            ana.require(Permission::BLOCK_USERS),
            Err(AuthError::Forbidden(_))
        ));
        assert_eq!(
            serde_json::to_value(&ana).unwrap(),
            json!({ "id": "123", "username": "ana", "role": "editor", "permissions": ["edit"] })
        );
    }

    #[test]
    fn strange_claims_give_no_permissions() {
        for data in [
            Value::Null,
            json!({}),
            json!({ "role": 123, "permissions": "edit" }),
            json!({ "role": ["admin"], "permissions": [1, null] }),
            json!({ "role": "Admin", "permissions": { "edit": true } }),
        ] {
            let user = user(data.clone());
            assert!(!user.can(EDIT) && !user.is_admin(), "{data}");
        }
        for admin in ["admin", "super_admin"] {
            assert!(user(json!({ "role": admin })).can(EDIT));
        }
    }

    #[actix_web::test]
    async fn needs_a_login() {
        let (req, mut payload) = TestRequest::default().to_http_parts();
        let nobody = CurrentUser::from_request(&req, &mut payload).await;
        assert!(matches!(nobody, Err(AuthError::Unauthorized(_))));
        req.extensions_mut().insert(user(json!({})));
        assert!(CurrentUser::from_request(&req, &mut payload).await.is_ok());
    }
}
