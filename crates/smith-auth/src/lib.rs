//! Users, JWT or cookie-session logins, and typed role guards for Actix Web.
//!
//! * [`AuthService`] signs and verifies tokens, hashes passwords and encrypts data.
//! * [`Accounts`] registers users, logs them in and out, and limits failed logins.
//!   It works with any database through [`UserStore`] and [`SessionStore`].
//! * [`TokenData`] adds your own data to tokens, such as the company of a user.
//! * [`JwtMiddleware`] or [`SessionMiddleware`] authenticates requests and
//!   provides the [`CurrentUser`]. With sessions, also use [`CrossOriginProtection`].
//! * [`AuthGuard`] and its aliases ([`RequireAdmin`], [`RequireAuth`], ...) check
//!   roles in handler signatures.
//!
//! ```
//! use actix_web::{App, web};
//! use smith_auth::{AuthService, JwtMiddleware, RequireAdmin, generate_secret};
//!
//! async fn admin(guard: RequireAdmin) -> String {
//!     format!("hello {}", guard.id)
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

pub mod accounts;
pub mod auth;
pub mod common;
pub mod stores;

// Accounts
pub use accounts::Accounts;
pub use accounts::config::AccountsConfig;
pub use accounts::cookie::SessionConfig;
pub use accounts::limiter::{LoginLimits, RequestLimits, client_ip};
pub use accounts::mailer::{Email, MailError, Mailer, Message};
pub use accounts::registration::Registration;
pub use accounts::token_data::TokenData;

// Auth & JWT
pub use auth::auth::{AuthService, TokenPair, generate_secret};
pub use auth::claims::{Claims, TokenType};
pub use auth::current_user::CurrentUser;

// Stores
pub use stores::{MemorySessions, MemoryUsers, MemoryVerifications};
pub use stores::{NewUser, Purpose, Session, StoreError, UserChange, UserRecord, Verification};
pub use stores::{SessionStore, UserStore, VerificationStore};

// Middleware
pub use common::middleware::cross_origin::CrossOriginProtection;
pub use common::middleware::jwt::JwtMiddleware;
pub use common::middleware::session::SessionMiddleware;

// Errors
pub use common::errors::AuthError;

// Guards & Roles
pub use common::guards::{AnyOf, AuthGuard, Authenticated, HasRole};
pub use common::guards::{RequireAdmin, RequireAnyRole, RequireAuth, RequireGuest, RequireUser};
pub use common::roles::{Admin, DefaultRoles, Guest, RequiredRole, Role, RoleType, User};

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeExamples;
