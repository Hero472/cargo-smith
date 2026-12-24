//! JWT authentication and typed role guards for Actix Web.
//!
//! * [`AuthService`] signs and verifies tokens, hashes passwords and encrypts data.
//! * [`JwtMiddleware`] authenticates requests and stores their [`Claims`].
//! * [`AuthGuard`] and its aliases ([`RequireAdmin`], [`RequireAuth`], ...) check
//!   roles in handler signatures.
//!
//! ```
//! use actix_web::{App, web};
//! use smith_auth::{AuthService, GuardClaims, JwtMiddleware, RequireAdmin, generate_secret};
//!
//! async fn admin(guard: RequireAdmin) -> String {
//!     format!("hello {}", guard.username())
//! }
//!
//! # fn main() -> Result<(), smith_auth::AuthError> {
//! let auth = AuthService::new(generate_secret())?;
//! let app = App::new().service(
//!     web::scope("/admin")
//!         .wrap(JwtMiddleware::new(auth))
//!         .route("", web::get().to(admin)),
//! );
//! # let _ = app;
//! # Ok(())
//! # }
//! ```

pub mod claims;
pub mod error;
pub mod guards;
pub mod middleware;
pub mod roles;
pub mod service;

pub use claims::{Claims, TokenType};
pub use error::AuthError;
pub use guards::{
    AnyOf, AuthGuard, Authenticated, GuardClaims, HasRole, RequireAdmin, RequireAnyRole,
    RequireAuth, RequireGuest, RequireUser,
};
pub use middleware::JwtMiddleware;
pub use roles::{Admin, DefaultRoles, Guest, RequiredRole, Role, RoleType, User};
pub use service::{AuthService, TokenPair, generate_secret};

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeExamples;
