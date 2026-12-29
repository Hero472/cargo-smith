use std::time::Duration;

use actix_web::cookie::{Cookie, SameSite, time};

/// Settings of the session cookie.
#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub cookie_name: String,
    /// Send the cookie over HTTPS only. Turn off just for local development.
    pub secure: bool,
    /// How long a login lasts without being used. [`SessionMiddleware`](crate::SessionMiddleware)
    /// starts it again when the user comes back, at most once a day.
    pub ttl: Duration,
}

impl Default for SessionConfig {
    /// A secure cookie named `session` that lasts 30 days without use.
    fn default() -> Self {
        Self {
            cookie_name: "session".to_string(),
            secure: true,
            ttl: Duration::from_secs(30 * 24 * 60 * 60),
        }
    }
}

impl SessionConfig {
    /// The cookie for a token from [`start_session`](crate::Accounts::start_session).
    /// JavaScript cannot read it.
    pub fn cookie(&self, token: String) -> Cookie<'static> {
        let seconds = i64::try_from(self.ttl.as_secs()).unwrap_or(i64::MAX);
        Cookie::build(self.cookie_name.clone(), token)
            .path("/")
            .http_only(true)
            .secure(self.secure)
            .same_site(SameSite::Lax)
            .max_age(time::Duration::seconds(seconds))
            .finish()
    }

    /// A cookie that makes the browser delete the session cookie.
    pub fn removal_cookie(&self) -> Cookie<'static> {
        let mut cookie = self.cookie(String::new());
        cookie.make_removal();
        cookie
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_are_protected() {
        let config = SessionConfig::default();
        let cookie = config.cookie("abc".into()).to_string();
        for part in [
            "session=abc",
            "HttpOnly",
            "Secure",
            "SameSite=Lax",
            "Path=/",
        ] {
            assert!(cookie.contains(part), "{cookie}");
        }
        let removal = config.removal_cookie().to_string();
        assert!(removal.contains("Max-Age=0") && removal.contains("Path=/"));
    }
}
