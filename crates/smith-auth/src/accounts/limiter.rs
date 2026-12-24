//! Slows down guessing passwords, codes and who has an account.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use actix_web::HttpRequest;

use crate::AuthError;
use crate::common::lock;

/// How many failed logins are allowed per account and per IP address.
#[derive(Debug, Clone, Copy)]
pub struct LoginLimits {
    pub per_account: u32,
    /// Higher than `per_account`, because offices and mobile networks share addresses.
    pub per_ip: u32,
    /// How long failures count, from the first one.
    pub window: Duration,
}

impl Default for LoginLimits {
    /// 10 failures per account and 50 per IP address, every 15 minutes.
    fn default() -> Self {
        Self {
            per_account: 10,
            per_ip: 50,
            window: Duration::from_secs(15 * 60),
        }
    }
}

/// How often one IP address may register, ask for an email and try a code, together.
#[derive(Debug, Clone, Copy)]
pub struct RequestLimits {
    pub per_ip: u32,
    pub window: Duration,
}

impl Default for RequestLimits {
    /// 30 every 15 minutes.
    fn default() -> Self {
        Self {
            per_ip: 30,
            window: Duration::from_secs(15 * 60),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    /// A username or an email.
    Name(String),
    Ip(IpAddr),
}

struct Count {
    count: u32,
    since: Instant,
}

/// Counts in memory, so each server process has its own counts.
pub(crate) struct Limiter {
    window: Duration,
    counts: Mutex<HashMap<Key, Count>>,
}

/// Expired entries are swept once the map grows past this.
const SWEEP_AT: usize = 10_000;

impl Limiter {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            counts: Mutex::default(),
        }
    }

    /// Adds one to every key, unless one of them has reached its limit.
    pub fn attempt(&self, keys: &[(Key, u32)]) -> Result<(), AuthError> {
        let window = self.window;
        let mut counts = lock(&self.counts);
        if counts.len() >= SWEEP_AT {
            counts.retain(|_, c| c.since.elapsed() < window);
        }

        for (key, limit) in keys {
            if let Some(c) = counts.get(key)
                && c.count >= *limit
                && let Some(left) = window.checked_sub(c.since.elapsed())
            {
                return Err(AuthError::TooManyAttempts {
                    retry_after: left.as_secs() + 1,
                });
            }
        }
        for (key, _) in keys {
            let new = || Count {
                count: 0,
                since: Instant::now(),
            };
            let entry = counts.entry(key.clone()).or_insert_with(new);
            if entry.since.elapsed() >= window {
                *entry = new();
            }
            entry.count += 1;
        }
        Ok(())
    }

    /// Counts a request from an address, if it is known.
    pub fn attempt_ip(&self, ip: Option<IpAddr>, limit: u32) -> Result<(), AuthError> {
        match ip {
            Some(ip) => self.attempt(&[(Key::Ip(network(ip)), limit)]),
            None => Ok(()),
        }
    }
}

pub(crate) struct LoginLimiter {
    limits: LoginLimits,
    failures: Limiter,
}

impl LoginLimiter {
    pub fn new(limits: LoginLimits) -> Self {
        Self {
            limits,
            failures: Limiter::new(limits.window),
        }
    }

    /// Counts an attempt as failed before its password is checked, so parallel
    /// requests cannot exceed the limit. Call [`succeeded`](Self::succeeded) after.
    pub fn attempt(&self, account: &str, ip: Option<IpAddr>) -> Result<(), AuthError> {
        let account = (Key::Name(account.to_string()), self.limits.per_account);
        let ip = ip.map(|ip| (Key::Ip(network(ip)), self.limits.per_ip));
        let keys: Vec<_> = std::iter::once(account).chain(ip).collect();
        self.failures.attempt(&keys)
    }

    /// Clears the account's failures and takes back this attempt for the address.
    ///
    /// The address keeps its other failures: otherwise an attacker could reset
    /// them by logging in to an account of their own.
    pub fn succeeded(&self, account: &str, ip: Option<IpAddr>) {
        let mut failures = lock(&self.failures.counts);
        failures.remove(&Key::Name(account.to_string()));
        if let Some(c) = ip.and_then(|ip| failures.get_mut(&Key::Ip(network(ip)))) {
            c.count = c.count.saturating_sub(1);
        }
    }
}

/// One IPv6 customer controls a whole /64, so count that as a single address.
fn network(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let [a, b, c, d, ..] = v6.segments();
            IpAddr::V6(Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
        }
        v4 => v4,
    }
}

/// Returns the client's IP address, for [`Accounts::login`](crate::Accounts::login).
///
/// Behind a reverse proxy every connection comes from the proxy. Set
/// `behind_proxy` to read the address it adds at the end of `X-Forwarded-For`.
/// Leave it off otherwise, since clients can send that header themselves.
pub fn client_ip(req: &HttpRequest, behind_proxy: bool) -> Option<IpAddr> {
    if behind_proxy {
        let header = req.headers().get_all("X-Forwarded-For").last()?;
        header
            .to_str()
            .ok()?
            .rsplit(',')
            .next()?
            .trim()
            .parse()
            .ok()
    } else {
        req.peer_addr().map(|addr| addr.ip())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::test::TestRequest;

    fn limiter(window: Duration) -> LoginLimiter {
        LoginLimiter::new(LoginLimits {
            per_account: 2,
            per_ip: 3,
            window,
        })
    }

    #[test]
    fn limits_accounts_and_addresses() {
        let limiter = limiter(Duration::from_secs(60));
        let ip = Some(IpAddr::from([1, 2, 3, 4]));
        assert!(limiter.attempt("ana", ip).is_ok());
        assert!(limiter.attempt("ana", ip).is_ok());
        assert!(matches!(
            limiter.attempt("ana", None),
            Err(AuthError::TooManyAttempts {
                retry_after: 1..=60
            })
        ));
        assert!(limiter.attempt("bob", ip).is_ok());
        assert!(limiter.attempt("eva", ip).is_err());
        assert!(limiter.attempt("eva", None).is_ok());
    }

    #[test]
    fn success_does_not_clear_the_address() {
        let limiter = limiter(Duration::from_secs(60));
        let ip = Some(IpAddr::from([1, 2, 3, 4]));
        for _ in 0..2 {
            limiter.attempt("victim", ip).unwrap();
        }
        limiter.attempt("attacker", ip).unwrap();
        limiter.succeeded("attacker", ip);
        limiter.attempt("other", ip).unwrap();
        assert!(limiter.attempt("other", ip).is_err());
    }

    #[test]
    fn failures_expire() {
        let limiter = limiter(Duration::ZERO);
        for _ in 0..5 {
            assert!(limiter.attempt("ana", None).is_ok());
        }
    }

    #[test]
    fn groups_ipv6_networks() {
        let ip = |s: &str| network(s.parse().unwrap());
        assert_eq!(ip("2001:db8:1:2::1"), ip("2001:db8:1:2:ffff::9"));
        assert_ne!(ip("2001:db8:1:2::1"), ip("2001:db8:1:3::1"));
        assert_eq!(ip("::ffff:1.2.3.4"), ip("1.2.3.4"));
    }

    #[test]
    fn forwarded_addresses_need_opting_in() {
        let req = TestRequest::default()
            .peer_addr("10.0.0.1:99".parse().unwrap())
            .insert_header(("X-Forwarded-For", "6.6.6.6, 1.2.3.4"))
            .to_http_request();
        assert_eq!(client_ip(&req, false), Some(IpAddr::from([10, 0, 0, 1])));
        assert_eq!(client_ip(&req, true), Some(IpAddr::from([1, 2, 3, 4])));
    }
}
