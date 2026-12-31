use std::thread;
use std::time::Duration;

use super::times::Times;
use crate::AuthError;
use crate::accounts::validation::MAX_USERNAME_CHARS;
use crate::common::limiter::{LoginLimits, RequestLimits};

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
    /// Whether anyone can [`register`](crate::Accounts::register). Turn it off if only
    /// people you [invite](crate::ActingAs::invite) may have an account. A
    /// [provider](crate::AccountsBuilder::with_providers) then only logs in users who exist.
    pub registration_open: bool,
    /// If there are any, only emails of these domains can register, such as
    /// `company.com`. Subdomains count as others. Users you create or invite are exempt.
    ///
    /// **It needs [`with_email`](crate::AccountsBuilder::with_email)**, or anyone could make up an
    /// address, so the app does not start without. Users then always have to verify theirs, as with
    /// [`verified_email_only`](Self::verified_email_only).
    pub allowed_email_domains: Vec<&'static str>,
    /// Whether [`register`](crate::Accounts::register) needs a username. Turn it off
    /// for users who log in with their email. Every user needs at least one of both.
    pub username_required: bool,
    /// Whether [`register`](crate::Accounts::register) needs an email. Without one,
    /// a user cannot recover a forgotten password.
    pub email_required: bool,
    /// Whether users must verify their email before they can log in. Users without
    /// an email, such as an administrator you created, still can.
    ///
    /// Together with [`with_email`](crate::AccountsBuilder::with_email), this also keeps
    /// strangers from finding out whether an email has an account.
    pub verified_email_required: bool,
    /// Whether users can log in, but not do anything else, until they verify their email.
    /// It needs [`with_email`](crate::AccountsBuilder::with_email).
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
    /// In characters. At least 1.
    pub min_username_length: usize,
    /// In characters. At most 64.
    pub max_username_length: usize,
    /// Usernames that users cannot choose, such as `admin` or `support`. Only exactly
    /// these, in upper or lower case. You can still give them to users you create.
    pub reserved_usernames: Vec<&'static str>,
    /// In characters.
    pub min_password_length: usize,
    /// How many passwords are hashed or checked at once, over all requests. The others wait.
    /// Codes sent by email count too.
    ///
    /// Each keeps a processor core busy for a fraction of a second, so without a limit many
    /// logins at once would slow down everything else. At least 1. Half of the cores by
    /// default.
    pub passwords_at_once: usize,
    /// Whether administrators of the app are leaders of every [team](crate::Teams).
    /// Otherwise they can manage teams, but have to add themselves to see their data.
    pub admins_enter_teams: bool,
    pub login_limits: LoginLimits,
    pub request_limits: RequestLimits,
    /// How long an access token works. Logging out cannot stop it earlier.
    pub access_ttl: Duration,
    /// How long a refresh token works. Each refresh starts it again.
    pub refresh_ttl: Duration,
    /// Emails users at each new login, in case it was someone else. Only to verified addresses.
    pub login_emails: bool,
    /// How long links and codes work.
    pub times: Times,
}

impl Default for AccountsConfig {
    /// Open to everyone. Username and email required, a login with either, but with
    /// [`AuthRoutes`] nothing else until the email is verified. Usernames of 3 to 64
    /// characters and passwords of 8, 15 minutes of access and 30 days to refresh.
    ///
    /// [`AuthRoutes`]: crate::AuthRoutes
    fn default() -> Self {
        Self {
            registration_open: true,
            allowed_email_domains: Vec::new(),
            username_required: true,
            email_required: true,
            verified_email_required: false,
            verified_email_only: true,
            login_with_email_only: false,
            min_username_length: 3,
            max_username_length: MAX_USERNAME_CHARS,
            reserved_usernames: Vec::new(),
            min_password_length: 8,
            passwords_at_once: half_of_the_cores(),
            admins_enter_teams: false,
            login_limits: LoginLimits::default(),
            request_limits: RequestLimits::default(),
            access_ttl: Duration::from_secs(15 * 60),
            refresh_ttl: Duration::from_secs(30 * 24 * 60 * 60),
            login_emails: true,
            times: Times::default(),
        }
    }
}

fn half_of_the_cores() -> usize {
    let cores = thread::available_parallelism().map_or(1, |cores| cores.get());
    (cores / 2).max(1)
}

impl AccountsConfig {
    /// Finds mistakes that would only show up later, or make the app insecure.
    pub(in crate::accounts) fn check(&self) -> Result<(), AuthError> {
        self.times.check()?;
        let (min, max) = (self.min_username_length, self.max_username_length);
        if min < 1 || min > max || max > MAX_USERNAME_CHARS {
            return Err(AuthError::setup(format!(
                "usernames must have at least 1 and at most {MAX_USERNAME_CHARS} characters"
            )));
        }
        if self.passwords_at_once < 1 {
            return Err(AuthError::setup(
                "passwords_at_once must be at least 1, or nobody could log in",
            ));
        }
        for domain in &self.allowed_email_domains {
            if !domain.contains('.') || domain.contains(['@', ' ', '*']) {
                return Err(AuthError::setup(format!(
                    "allowed_email_domains: `{domain}` must be a domain such as `company.com`"
                )));
            }
        }
        Ok(())
    }

    /// Whether someone can register with an email, in lowercase.
    pub(in crate::accounts) fn allows_email(&self, email: &str) -> bool {
        let domain = email.rsplit_once('@').map_or("", |(_, domain)| domain);
        let mut allowed = self.allowed_email_domains.iter();
        allowed.len() == 0 || allowed.any(|other| other.eq_ignore_ascii_case(domain))
    }
}
