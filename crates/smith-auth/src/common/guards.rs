//! Role-based access control guards for Actix Web handlers.

use crate::common::roles::{Admin, Guest, RequiredRole, User};
use crate::{AuthError, CurrentUser};
use actix_web::{FromRequest, HttpMessage, HttpRequest, dev::Payload};
use std::future::{Ready, ready};
use std::marker::PhantomData;
use std::ops::Deref;

/// A type that specifies a role requirement for `AuthGuard`.
pub trait RoleRequirement {
    /// Returns `true` if the given role string satisfies the requirement.
    fn is_satisfied_by(role_str: &str) -> bool;

    /// Human-readable description of the requirement, used in error messages.
    fn requirement() -> &'static str;
}

// --- Single Role (existing RequiredRole markers) ---

impl<T: RequiredRole> RoleRequirement for T {
    fn is_satisfied_by(role_str: &str) -> bool {
        role_str == T::ROLE.as_str()
    }

    fn requirement() -> &'static str {
        T::ROLE.as_str()
    }
}

// --- AnyOf for multiple roles ---

/// Combines multiple role requirements: satisfies if *any* of them match.
///
/// # Example
/// ```
/// use smith_auth::{Admin, AnyOf, AuthGuard, User};
/// type RequireStaff = AuthGuard<AnyOf<(Admin, User)>>;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AnyOf<T>(PhantomData<T>);

impl<T: TupleOfRoleRequirements> RoleRequirement for AnyOf<T> {
    fn is_satisfied_by(role_str: &str) -> bool {
        T::any_satisfies(role_str)
    }

    fn requirement() -> &'static str {
        "one of the allowed roles"
    }
}

/// Helper trait for combining multiple role requirements (used by [`AnyOf`]).
pub trait TupleOfRoleRequirements {
    fn any_satisfies(role_str: &str) -> bool;
}

// Implement for tuples of length 1 to 6
macro_rules! impl_tuple_roles {
    ($($T:ident),*) => {
        impl<$($T: RoleRequirement),*> TupleOfRoleRequirements for ($($T,)*) {
            fn any_satisfies(role_str: &str) -> bool {
                false $(|| $T::is_satisfied_by(role_str))*
            }
        }
    };
}

impl_tuple_roles!(T1);
impl_tuple_roles!(T1, T2);
impl_tuple_roles!(T1, T2, T3);
impl_tuple_roles!(T1, T2, T3, T4);
impl_tuple_roles!(T1, T2, T3, T4, T5);
impl_tuple_roles!(T1, T2, T3, T4, T5, T6);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Authenticated;

impl RoleRequirement for Authenticated {
    fn is_satisfied_by(_role_str: &str) -> bool {
        true
    }

    fn requirement() -> &'static str {
        "valid authentication (any role accepted)"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HasRole;

impl RoleRequirement for HasRole {
    fn is_satisfied_by(role_str: &str) -> bool {
        !role_str.is_empty()
    }

    fn requirement() -> &'static str {
        "any non-empty role"
    }
}

/// Guard that enforces a role requirement on an Actix Web handler.
///
/// Dereferences to the [`CurrentUser`], so a handler can use `guard.id` or
/// `guard.is_admin()`.
///
/// Use the type aliases [`RequireAuth`], [`RequireAdmin`], [`RequireUser`],
/// [`RequireGuest`], or [`RequireAnyRole`] for common cases, or
/// `AuthGuard::<YourMarker>` for custom roles.
pub struct AuthGuard<R: RoleRequirement = Authenticated> {
    pub user: CurrentUser,
    _marker: PhantomData<R>,
}

impl<R: RoleRequirement> Deref for AuthGuard<R> {
    type Target = CurrentUser;

    fn deref(&self) -> &CurrentUser {
        &self.user
    }
}

impl<R: RoleRequirement> FromRequest for AuthGuard<R> {
    type Error = AuthError;
    type Future = Ready<Result<Self, Self::Error>>;

    fn from_request(req: &HttpRequest, _: &mut Payload) -> Self::Future {
        let user = req.extensions().get::<CurrentUser>().cloned();
        ready(match user {
            None => Err(AuthError::Unauthorized("not authenticated")),
            Some(user) if R::is_satisfied_by(user.role.as_deref().unwrap_or("")) => Ok(Self {
                user,
                _marker: PhantomData,
            }),
            Some(user) => Err(AuthError::Forbidden(format!(
                "insufficient permissions: requires '{}', found '{}'",
                R::requirement(),
                user.role.as_deref().unwrap_or("<none>")
            ))),
        })
    }
}

/// Guard that only checks that someone is logged in (any role or no role).
pub type RequireAuth = AuthGuard<Authenticated>;

/// Guard that requires the user to have *some* role (any non-empty value).
pub type RequireAnyRole = AuthGuard<HasRole>;

/// Guard requiring the `admin` role.
pub type RequireAdmin = AuthGuard<Admin>;
/// Guard requiring the `user` role.
pub type RequireUser = AuthGuard<User>;
/// Guard requiring the `guest` role.
pub type RequireGuest = AuthGuard<Guest>;

/// Generates guard type aliases for custom role markers.
///
/// ```
/// smith_auth::define_custom_roles! { AppRoles { Editor => EditorRole } }
/// smith_auth::create_auth_aliases! { EditorRole => RequireEditor }
///
/// async fn edit(_guard: RequireEditor) {}
/// ```
#[macro_export]
macro_rules! create_auth_aliases {
    ($($marker:ty => $alias:ident),* $(,)?) => {
        $(
            pub type $alias = $crate::common::guards::AuthGuard<$marker>;
        )*
    };
}

#[cfg(test)]
mod tests {
    use crate::{Claims, DefaultRoles, RoleType, TokenType, define_custom_roles};

    use super::*;
    use actix_web::test::TestRequest;
    use serde_json::json;

    fn create_claims(role: &str) -> Claims {
        Claims {
            sub: "123".to_string(),
            exp: 9999999999,
            token_type: TokenType::Access,
            data: json!({
                "username": "testuser",
                "role": role
            }),
            iat: 999999999,
            sid: Some("login".to_string()),
            jti: None,
        }
    }

    #[test]
    fn default_roles_as_str() {
        assert_eq!(DefaultRoles::Admin.as_str(), "admin");
        assert_eq!(DefaultRoles::User.as_str(), "user");
        assert_eq!(DefaultRoles::Guest.as_str(), "guest");
    }

    #[test]
    fn default_required_role_constants() {
        assert_eq!(Admin::ROLE.as_str(), "admin");
        assert_eq!(User::ROLE.as_str(), "user");
        assert_eq!(Guest::ROLE.as_str(), "guest");
    }

    define_custom_roles! {
        TestRoles {
            Editor => EditorRole,
            Viewer => ViewerRole,
        }
    }

    #[test]
    fn custom_roles_macro_generates_correctly() {
        use TestRoles::*;
        assert_eq!(Editor.as_str(), "editor");
        assert_eq!(Viewer.as_str(), "viewer");
        assert_eq!(EditorRole::ROLE.as_str(), "editor");
        assert_eq!(ViewerRole::ROLE.as_str(), "viewer");
        assert_eq!("viewer".parse(), Ok(Viewer));
        assert!("nobody".parse::<TestRoles>().is_err());
        assert_eq!(serde_json::to_value(Editor).unwrap(), "editor");
        assert_eq!(
            serde_json::from_value::<TestRoles>(json!("editor")).unwrap(),
            Editor
        );
    }

    #[actix_web::test]
    async fn auth_guard_single_role_succeeds() {
        let claims = create_claims("admin");
        let (req, mut payload) = TestRequest::default().to_http_parts();
        req.extensions_mut().insert(CurrentUser::from(claims));

        let result = AuthGuard::<Admin>::from_request(&req, &mut payload).await;
        assert!(result.is_ok());
    }

    #[actix_web::test]
    async fn auth_guard_single_role_fails_wrong_role() {
        let claims = create_claims("user");
        let (req, mut payload) = TestRequest::default().to_http_parts();
        req.extensions_mut().insert(CurrentUser::from(claims));

        let result = AuthGuard::<Admin>::from_request(&req, &mut payload).await;
        match result {
            Err(AuthError::Forbidden(msg)) => assert!(msg.starts_with("insufficient permissions")),
            _ => panic!("Expected Forbidden"),
        }
    }

    #[actix_web::test]
    async fn auth_guard_anyof_succeeds_with_either_role() {
        let claims = create_claims("user");
        let (req, mut payload) = TestRequest::default().to_http_parts();
        req.extensions_mut().insert(CurrentUser::from(claims));

        let result = AuthGuard::<AnyOf<(Admin, User)>>::from_request(&req, &mut payload).await;
        assert!(result.is_ok());
    }

    #[actix_web::test]
    async fn auth_guard_anyof_fails_with_neither_role() {
        let claims = create_claims("guest");
        let (req, mut payload) = TestRequest::default().to_http_parts();
        req.extensions_mut().insert(CurrentUser::from(claims));

        let result = AuthGuard::<AnyOf<(Admin, User)>>::from_request(&req, &mut payload).await;
        match result {
            Err(AuthError::Forbidden(msg)) => assert!(msg.starts_with("insufficient permissions")),
            _ => panic!("Expected Forbidden"),
        }
    }

    #[actix_web::test]
    async fn auth_guard_norole_succeeds_with_any_role() {
        let claims = create_claims("guest");
        let (req, mut payload) = TestRequest::default().to_http_parts();
        req.extensions_mut().insert(CurrentUser::from(claims));

        let result = AuthGuard::<Authenticated>::from_request(&req, &mut payload).await;
        assert!(result.is_ok());
    }

    #[actix_web::test]
    async fn require_auth_success_with_missing_role() {
        let mut claims = create_claims("admin");
        claims.data = json!({ "username": "test" }); // no role
        let (req, mut payload) = TestRequest::default().to_http_parts();
        req.extensions_mut().insert(CurrentUser::from(claims));

        let result = RequireAuth::from_request(&req, &mut payload).await;
        assert!(result.is_ok());
    }

    #[actix_web::test]
    async fn guard_fails_when_nobody_is_logged_in() {
        let (req, mut payload) = TestRequest::default().to_http_parts();

        let result = AuthGuard::<Admin>::from_request(&req, &mut payload).await;
        match result {
            Err(AuthError::Unauthorized(msg)) => assert_eq!(msg, "not authenticated"),
            _ => panic!("Expected Unauthorized"),
        }
    }

    #[actix_web::test]
    async fn require_any_role_fails_with_missing_role() {
        let mut claims = create_claims("admin");
        claims.data = json!({ "username": "test" }); // no role
        let (req, mut payload) = TestRequest::default().to_http_parts();
        req.extensions_mut().insert(CurrentUser::from(claims));

        let result = RequireAnyRole::from_request(&req, &mut payload).await;
        match result {
            Err(AuthError::Forbidden(msg)) => assert!(msg.starts_with("insufficient permissions")),
            _ => panic!("Expected Forbidden due to missing role"),
        }
    }

    #[actix_web::test]
    async fn guard_fails_when_role_field_missing() {
        let mut claims = create_claims("admin");
        claims.data = json!({ "username": "test" }); // no "role"
        let (req, mut payload) = TestRequest::default().to_http_parts();
        req.extensions_mut().insert(CurrentUser::from(claims));

        let result = RequireAdmin::from_request(&req, &mut payload).await;
        match result {
            Err(AuthError::Forbidden(msg)) => assert!(msg.starts_with("insufficient permissions")),
            _ => panic!("Expected Forbidden due to missing role"),
        }
    }

    #[actix_web::test]
    async fn guard_fails_when_role_not_deserializable() {
        let mut claims = create_claims("admin");
        claims.data = json!({ "username": "test", "role": 123 }); // not a string
        let (req, mut payload) = TestRequest::default().to_http_parts();
        req.extensions_mut().insert(CurrentUser::from(claims));

        let result = RequireAdmin::from_request(&req, &mut payload).await;
        match result {
            Err(AuthError::Forbidden(msg)) => assert!(msg.starts_with("insufficient permissions")),
            _ => panic!("Expected Forbidden due to invalid role type"),
        }
    }

    #[test]
    fn current_user_from_claims() {
        let user = CurrentUser::from(create_claims("user"));
        assert_eq!(
            (&*user.id, user.username.as_deref()),
            ("123", Some("testuser"))
        );
        assert!(user.is_user() && !user.is_admin());
        assert_eq!(user.session_id.as_deref(), Some("login"));
        assert_eq!(
            serde_json::to_value(&user).unwrap(),
            json!({ "id": "123", "username": "testuser", "role": "user" })
        );
    }
}
