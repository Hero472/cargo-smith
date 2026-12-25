use actix_web::{HttpMessage, dev::ServiceRequest};

use super::gate::{Gate, impl_gate_middleware};
use crate::{AuthError, CurrentUser, Permission};

/// Actix Web middleware that only lets users with a permission in, for a whole
/// section of an app. For a single handler, use [`CurrentUser::require`].
///
/// It needs to know the user, so wrap [`JwtMiddleware`](crate::JwtMiddleware) or
/// [`SessionMiddleware`](crate::SessionMiddleware) *after* it. In the wrong order,
/// nobody gets in:
///
/// ```
/// use actix_web::web;
/// use smith_auth::{AuthService, JwtMiddleware, Permission, RequirePermission};
///
/// # fn example(auth: AuthService) {
/// let section = web::scope("/admin/users")
///     .wrap(RequirePermission::new(Permission::VIEW_USERS))
///     .wrap(JwtMiddleware::new(auth));
/// # let _ = section;
/// # }
/// ```
#[derive(Clone)]
pub struct RequirePermission(Permission);

impl RequirePermission {
    pub fn new(permission: Permission) -> Self {
        Self(permission)
    }
}

impl Gate for RequirePermission {
    async fn check(&self, req: &ServiceRequest) -> Result<(), AuthError> {
        match req.extensions().get::<CurrentUser>() {
            Some(user) => user.require(self.0),
            None => Err(AuthError::Unauthorized("not logged in")),
        }
    }
}

impl_gate_middleware!(RequirePermission);
