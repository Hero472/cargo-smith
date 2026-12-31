use std::time::Duration;

use crate::AuthError;

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// How long links, codes and unfinished logins work. Part of
/// [`AccountsConfig`](crate::AccountsConfig).
///
/// ```
/// use std::time::Duration;
/// use smith_auth::{AccountsConfig, Times};
///
/// let config = AccountsConfig {
///     times: Times {
///         reset_link: Duration::from_secs(30 * 60),
///         ..Default::default()
///     },
///     ..Default::default()
/// };
/// ```
///
/// Each has a maximum, because an old link in an old email is a risk. If your emails say
/// how long a link works, change them too.
#[derive(Debug, Clone, Copy)]
pub struct Times {
    /// The link to verify an email. 24 hours, at most 7 days.
    pub verify_link: Duration,
    /// The six digits in the same email. 10 minutes, at most an hour, and never longer than
    /// the link.
    pub verify_code: Duration,
    /// The link to choose a new password. An hour, at most 24.
    pub reset_link: Duration,
    /// The link of an [invitation](crate::ActingAs::invite). 7 days, at most 30.
    pub invitation: Duration,
    /// To type the code of the phone after the password. 5 minutes, at most 15.
    pub login_code: Duration,
    /// To scan the QR code and type the first code. 10 minutes, at most an hour.
    pub two_factor_setup: Duration,
    /// To come back from a provider such as Google. 10 minutes, at most an hour.
    pub provider_login: Duration,
}

impl Default for Times {
    fn default() -> Self {
        Self {
            verify_link: DAY,
            verify_code: 10 * MINUTE,
            reset_link: HOUR,
            invitation: 7 * DAY,
            login_code: 5 * MINUTE,
            two_factor_setup: 10 * MINUTE,
            provider_login: 10 * MINUTE,
        }
    }
}

impl Times {
    /// None may be zero or over its maximum.
    pub(in crate::accounts) fn check(&self) -> Result<(), AuthError> {
        for (name, time, max) in [
            ("verify_link", self.verify_link, 7 * DAY),
            ("verify_code", self.verify_code, HOUR),
            ("reset_link", self.reset_link, DAY),
            ("invitation", self.invitation, 30 * DAY),
            ("login_code", self.login_code, 15 * MINUTE),
            ("two_factor_setup", self.two_factor_setup, HOUR),
            ("provider_login", self.provider_login, HOUR),
        ] {
            if time.is_zero() || time > max {
                return Err(AuthError::setup(format!(
                    "Times::{name} must be more than zero and at most {} minutes",
                    max.as_secs() / 60
                )));
            }
        }
        Ok(())
    }
}
