use std::time::Duration;

use super::limiter::{LoginLimits, RequestLimits};

/// Settings of [`Accounts`](crate::Accounts).
///
/// ```
/// use smith_auth::AccountsConfig;
///
/// let config = AccountsConfig {
///     min_password_length: 12,
///     ..Default::default()
/// };
/// ```
#[derive(Debug, Clone)]
pub struct AccountsConfig {
    /// Whether [`register`](crate::Accounts::register) needs a username. Turn it off
    /// for users who log in with their email. Every user needs at least one of both.
    pub username_required: bool,
    /// Whether [`register`](crate::Accounts::register) needs an email. Without one,
    /// a user cannot recover a forgotten password.
    pub email_required: bool,
    /// Whether users must verify their email before they can log in. Users without
    /// an email, such as an administrator you created, still can.
    ///
    /// Together with [`with_email`](crate::Accounts::with_email), this also keeps
    /// strangers from finding out whether an email has an account.
    pub verified_email_required: bool,
    /// Whether users can log in, but not do anything else, until they verify their email.
    /// It needs [`with_email`](crate::Accounts::with_email).
    ///
    /// [`AuthRoutes`](crate::AuthRoutes) applies it: to its own routes, and to yours with
    /// [`login_required`](crate::AuthRoutes::login_required). **If you use
    /// [`SessionMiddleware`](crate::SessionMiddleware) or
    /// [`JwtMiddleware`](crate::JwtMiddleware) yourself**, call
    /// [`CurrentUser::require_verified_email`](crate::CurrentUser::require_verified_email).
    pub verified_email_only: bool,
    /// Whether [`login`](crate::Accounts::login) accepts only the email, and not the
    /// username. Users without an email cannot log in then.
    pub login_with_email_only: bool,
    /// In characters.
    pub min_password_length: usize,
    /// Whether administrators of the app are leaders of every [team](crate::Teams).
    /// Otherwise they can manage teams, but have to add themselves to see their data.
    pub admins_enter_teams: bool,
    pub login_limits: LoginLimits,
    pub request_limits: RequestLimits,
    /// How long an access token works. Logging out cannot stop it earlier.
    pub access_ttl: Duration,
    /// How long a refresh token works. Each refresh starts it again.
    pub refresh_ttl: Duration,
}

impl Default for AccountsConfig {
    /// Username and email required, a login with either, but with [`AuthRoutes`] nothing
    /// else until the email is verified. Passwords of 8 characters, 15 minutes of access
    /// and 7 days to refresh.
    ///
    /// [`AuthRoutes`]: crate::AuthRoutes
    fn default() -> Self {
        Self {
            username_required: true,
            email_required: true,
            verified_email_required: false,
            verified_email_only: true,
            login_with_email_only: false,
            min_password_length: 8,
            admins_enter_teams: false,
            login_limits: LoginLimits::default(),
            request_limits: RequestLimits::default(),
            access_ttl: Duration::from_secs(15 * 60),
            refresh_ttl: Duration::from_secs(7 * 24 * 60 * 60),
        }
    }
}
