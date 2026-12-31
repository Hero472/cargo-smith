//! Users, JWT or cookie-session logins, roles and permissions for Actix Web.
//!
//! * [`AuthService`] signs and verifies tokens, hashes passwords and encrypts data.
//! * [`Accounts`] registers users, logs them in and out, and limits failed logins.
//!   It works with any database through [`UserStore`] and [`SessionStore`].
//!   `SqlStore` is ready for PostgreSQL, SQLite and Turso, with the feature `postgres`,
//!   `sqlite` or `turso`.
//! * [`with_providers`](crate::AccountsBuilder::with_providers) lets users log in with Google, GitHub, Discord or
//!   another [`Provider`]. The three need the feature `oauth`.
//! * [`with_two_factor`](crate::AccountsBuilder::with_two_factor) asks users who want it for a code from their phone too.
//! * [`AppMailer`] writes the emails for all of this. Change them with [`Emails`], their look
//!   with a [`Theme`], and write your own with [`EmailBuilder`]. `SmtpSender` and `MicrosoftSender` send them, with the feature `smtp` or
//!   `microsoft`, or any other service through [`SendEmail`].
//! * [`Teams`] groups users, with a role in each team that only counts there.
//! * [`UserData`] asks users for your own data when they register, such as their company.
//! * [`TokenData`] adds your own data to tokens.
//! * [`Events`] tells you when someone registers, logs in or is deleted.
//! * [`AuthRoutes`] adds all of this to an app as ready-made routes. Or write your own:
//! * [`JwtMiddleware`] or [`SessionMiddleware`] authenticates requests and
//!   provides the [`CurrentUser`]. With sessions, also use [`CrossOriginProtection`].
//! * [`Role`] and [`Permission`] say who may do what. Check them with
//!   [`CurrentUser::require`], or for a whole section with [`RequirePermission`].
//! * [`Accounts::acting_as`] lets some users block, delete or promote others, without
//!   giving them more power than they have.
//!
//! **New here?** The [guides](https://github.com/Hero472/cargo-smith/tree/main/crates/smith-auth#guides)
//! start with a complete app, and explain each topic. This is the reference.
//!
//! ```
//! use actix_web::{App, web};
//! use smith_auth::{AuthError, AuthService, CurrentUser, JwtMiddleware, Permission};
//! use smith_auth::generate_secret;
//!
//! const EDIT_POSTS: Permission = Permission::new("edit_posts");
//!
//! async fn edit_post(user: CurrentUser) -> Result<String, AuthError> {
//!     user.require(EDIT_POSTS)?;
//!     Ok(format!("edited by {}", user.id))
//! }
//!
//! # fn main() -> Result<(), smith_auth::AuthError> {
//! let auth = AuthService::new(generate_secret())?;
//! let app = App::new().service(
//!     web::scope("/posts")
//!         .wrap(JwtMiddleware::new(auth))
//!         .route("", web::put().to(edit_post)),
//! );
//! # let _ = app;
//! # Ok(())
//! # }
//! ```

mod accounts;
mod auth;
mod common;
mod emails;
mod middleware;
mod providers;
mod roles;
mod routes;
mod stores;
mod teams;
mod two_factor;

// Accounts
pub use accounts::admin::acting_as::ActingAs;
pub use accounts::admin::as_system::AsSystem;
pub use accounts::events::{Event, Events};
pub use accounts::login::cookie::SessionConfig;
pub use accounts::login::logged_in::LoggedIn;
pub use accounts::login::token_data::TokenData;
pub use accounts::messages::mailer::{Email, MailError, Mailer, Message};
pub use accounts::registration::register::Registration;
pub use accounts::registration::user_data::UserData;
pub use accounts::setup::config::AccountsConfig;
pub use accounts::setup::times::Times;
pub use accounts::{Accounts, AccountsBuilder};
pub use common::limiter::{LoginLimits, RequestLimits, client_ip, client_ip_behind};

// Emails
pub use emails::app_mailer::{AppMailer, Pages};
pub use emails::builder::EmailBuilder;
pub use emails::content::{EmailContent, EmailFile};
pub use emails::defaults::{DefaultEmails, Emails, LoginDetails, Recipient};
pub use emails::image::Image;
pub use emails::senders::SendEmail;
pub use emails::senders::memory::{MemoryEmails, SentEmail};
#[cfg(feature = "microsoft")]
pub use emails::senders::microsoft::{MicrosoftSender, MicrosoftSettings};
pub use emails::senders::print::PrintEmails;
#[cfg(feature = "smtp")]
pub use emails::senders::smtp::{SmtpSender, SmtpSettings};
pub use emails::theme::Theme;

// Auth & JWT
pub use auth::claims::{Claims, TokenType};
pub use auth::current_user::CurrentUser;
pub use auth::service::{AuthService, TokenPair, generate_secret};

// Stores
pub use stores::{MemorySessions, MemoryTeams, MemoryUsers, MemoryVerifications};
pub use stores::{NewTeam, Team, TeamChange, TeamMember, TeamStore};
pub use stores::{NewUser, Purpose, Session, StoreError, UserChange, UserRecord, Verification};
pub use stores::{SessionStore, UserStore, VerificationStore};

// SQL databases, with the version of `sqlx` that `SqlStore` takes
#[cfg(any(feature = "postgres", feature = "sqlite"))]
pub use sqlx;
#[cfg(any(feature = "postgres", feature = "sqlite", feature = "turso"))]
pub use stores::SqlStore;

// Middleware
pub use middleware::cross_origin::CrossOriginProtection;
pub use middleware::jwt::JwtMiddleware;
pub use middleware::permission::RequirePermission;
pub use middleware::session::SessionMiddleware;

// Ready-made routes
pub use routes::{AuthRoutes, LoginRequired};

// Errors
pub use common::errors::AuthError;

// Roles
pub use roles::{Permission, Role};

// Teams
pub use teams::{InTeam, Member, Teams};

// Logins with other providers
pub use async_trait::async_trait;
#[cfg(feature = "oauth")]
pub use providers::{Discord, GitHub, Google, OAuthClient, OAuthSettings};
pub use providers::{LoginRequest, Provider, ProviderError, ProviderKind, ProviderUser};
pub use providers::{ProviderAnswer, ProviderLogin, ProviderOutcome, ProviderStart};
pub use stores::{Identity, IdentityStore, LoginAttempt, MemoryIdentities};

// Two-factor login
pub use stores::{MemoryTwoFactor, PendingLogin, TwoFactor, TwoFactorStore};
pub use two_factor::Login;

/// Compiles the examples in the README and the guides.
#[cfg(doctest)]
mod guides {
    #[doc = include_str!("../README.md")]
    struct Readme;
    #[doc = include_str!("../docs/getting-started.md")]
    struct GettingStarted;
    #[doc = include_str!("../docs/routes.md")]
    struct Routes;
    #[doc = include_str!("../docs/personalization.md")]
    struct Personalization;
    #[doc = include_str!("../docs/how-it-works.md")]
    struct HowItWorks;
    #[doc = include_str!("../docs/accounts.md")]
    struct Accounts;
    #[cfg(all(feature = "smtp", feature = "microsoft"))]
    #[doc = include_str!("../docs/emails.md")]
    struct Emails;
    #[doc = include_str!("../docs/tokens-and-sessions.md")]
    struct TokensAndSessions;
    #[doc = include_str!("../docs/roles.md")]
    struct Roles;
    #[doc = include_str!("../docs/teams.md")]
    struct Teams;
    #[cfg(feature = "oauth")]
    #[doc = include_str!("../docs/providers.md")]
    struct Providers;
    #[doc = include_str!("../docs/two-factor.md")]
    struct TwoFactor;
    #[cfg(all(feature = "postgres", feature = "sqlite", feature = "turso"))]
    #[doc = include_str!("../docs/databases.md")]
    struct Databases;
    #[doc = include_str!("../docs/production.md")]
    struct Production;
}
