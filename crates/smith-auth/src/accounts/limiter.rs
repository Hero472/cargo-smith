//! Slows down guessing passwords, codes and who has an account.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use actix_web::HttpRequest;

use crate::AuthError;
use crate::common::lock;

/// How many failed logins are allowed.
///
/// Counting only per account would let anyone lock a user out by failing on
/// purpose. So most of the limits are per address, and need the `ip` of
/// [`Accounts::login`](crate::Accounts::login).
#[derive(Debug, Clone, Copy)]
pub struct LoginLimits {
    /// For one account from one IP address.
    pub per_account_and_ip: u32,
    /// For all accounts from one IP address. Higher, because offices and mobile
    /// networks share addresses.
    pub per_ip: u32,
    /// For one account from all addresses together, against guessing from many at
    /// once. Addresses where the user logged in before are exempt.
    pub per_account: u32,
    /// How long failures count, from the first one.
    pub window: Duration,
}

impl Default for LoginLimits {
    /// 10 per account and address, 50 per address and 100 per account, every 15
    /// minutes.
    fn default() -> Self {
        Self {
            per_account_and_ip: 10,
            per_ip: 50,
            per_account: 100,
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
    NameAndIp(String, Option<IpAddr>),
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

    /// Forgets the attempts of a key.
    pub fn clear(&self, key: &Key) {
        lock(&self.counts).remove(key);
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
    /// When a name last logged in from an address.
    known: Mutex<HashMap<(String, IpAddr), Instant>>,
}

const KNOWN_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const MAX_KNOWN: usize = 100_000;

impl LoginLimiter {
    pub fn new(limits: LoginLimits) -> Self {
        Self {
            limits,
            failures: Limiter::new(limits.window),
            known: Mutex::default(),
        }
    }

    /// Counts an attempt as failed before its password is checked, so parallel
    /// requests cannot exceed the limit. Call [`succeeded`](Self::succeeded) after.
    pub fn attempt(&self, name: &str, ip: Option<IpAddr>) -> Result<(), AuthError> {
        self.failures.attempt(&self.keys(name, ip))
    }

    /// Clears the failures of this name and address, and takes back this attempt
    /// from the shared counts.
    ///
    /// Those keep their other failures: otherwise an attacker could reset the count
    /// of an address by logging in to an account of their own.
    pub fn succeeded(&self, name: &str, ip: Option<IpAddr>) {
        let keys = self.keys(name, ip);
        let mut failures = lock(&self.failures.counts);
        for (key, _) in keys {
            if matches!(key, Key::NameAndIp(..)) {
                failures.remove(&key);
            } else if let Some(c) = failures.get_mut(&key) {
                c.count = c.count.saturating_sub(1);
            }
        }
    }

    /// Exempts an address where the user logged in from the limit per account.
    pub fn remember(&self, name: &str, ip: Option<IpAddr>) {
        let Some(ip) = ip else { return };
        let mut known = lock(&self.known);
        if known.len() >= MAX_KNOWN {
            known.retain(|_, since| since.elapsed() < KNOWN_FOR);
        }
        if known.len() >= MAX_KNOWN {
            // Only means that the limit applies again until the next login.
            known.clear();
        }
        known.insert((name.to_string(), network(ip)), Instant::now());
    }

    /// Forgets the failures and the known addresses of a name.
    pub fn reset(&self, name: &str) {
        lock(&self.failures.counts).retain(|key, _| match key {
            Key::Name(other) | Key::NameAndIp(other, _) => other != name,
            Key::Ip(_) => true,
        });
        lock(&self.known).retain(|(other, _), _| other != name);
    }

    fn keys(&self, name: &str, ip: Option<IpAddr>) -> Vec<(Key, u32)> {
        let ip = ip.map(network);
        let both = Key::NameAndIp(name.to_string(), ip);
        let mut keys = vec![(both, self.limits.per_account_and_ip)];
        // Without an address, the first limit already covers the whole account.
        if let Some(ip) = ip {
            keys.push((Key::Ip(ip), self.limits.per_ip));
            if !self.is_known(name, ip) {
                keys.push((Key::Name(name.to_string()), self.limits.per_account));
            }
        }
        keys
    }

    fn is_known(&self, name: &str, network: IpAddr) -> bool {
        lock(&self.known)
            .get(&(name.to_string(), network))
            .is_some_and(|since| since.elapsed() < KNOWN_FOR)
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
///
/// Behind more than one proxy, use [`client_ip_behind`].
pub fn client_ip(req: &HttpRequest, behind_proxy: bool) -> Option<IpAddr> {
    client_ip_behind(req, usize::from(behind_proxy))
}

/// Like [`client_ip`], behind a number of proxies. For example 2 if Cloudflare is in front
/// of the proxy of your host.
///
/// Each proxy adds the address that it was called from at the end of `X-Forwarded-For`, so
/// the client is that many places from the end. What comes before, clients can make up.
///
/// **Count exactly.** With too few, all users share the address of a proxy. With too many, or
/// if clients can reach an inner proxy directly, they can make up their address.
pub fn client_ip_behind(req: &HttpRequest, proxies: usize) -> Option<IpAddr> {
    if proxies == 0 {
        return req.peer_addr().map(|addr| addr.ip());
    }
    // Several headers count as one long one.
    let headers = req.headers().get_all("X-Forwarded-For");
    let addresses: Vec<&str> = headers
        .flat_map(|header| header.to_str().unwrap_or_default().split(','))
        .collect();
    // With fewer addresses the request skipped a proxy, and the first one is of the client.
    let client = addresses.len().saturating_sub(proxies);
    let address = addresses.get(client)?.trim();
    // Some proxies add the port.
    let with_port = || address.parse().ok().map(|a: SocketAddr| a.ip());
    address.parse().ok().or_else(with_port)
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::test::TestRequest;

    fn limiter(window: Duration) -> LoginLimiter {
        LoginLimiter::new(LoginLimits {
            per_account_and_ip: 2,
            per_ip: 3,
            per_account: 4,
            window,
        })
    }

    fn ip(last: u8) -> Option<IpAddr> {
        Some(IpAddr::from([1, 2, 3, last]))
    }

    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn strangers_only_lock_themselves_out() {
        let limiter = limiter(MINUTE);
        for _ in 0..2 {
            limiter.attempt("ana", ip(1)).unwrap();
        }
        assert!(matches!(
            limiter.attempt("ana", ip(1)),
            Err(AuthError::TooManyAttempts {
                retry_after: 1..=60
            })
        ));
        assert!(limiter.attempt("ana", ip(2)).is_ok());
    }

    #[test]
    fn limits_one_address_guessing_many_accounts() {
        let limiter = limiter(MINUTE);
        for name in ["ana", "bob", "eva"] {
            limiter.attempt(name, ip(1)).unwrap();
        }
        assert!(limiter.attempt("max", ip(1)).is_err());
        assert!(limiter.attempt("max", ip(2)).is_ok());
    }

    #[test]
    fn limits_many_addresses_except_known_ones() {
        let limiter = limiter(MINUTE);
        limiter.attempt("ana", ip(100)).unwrap();
        limiter.succeeded("ana", ip(100));
        limiter.remember("ana", ip(100));
        for last in 1..=4 {
            limiter.attempt("ana", ip(last)).unwrap();
        }
        assert!(limiter.attempt("ana", ip(5)).is_err());
        assert!(limiter.attempt("ana", ip(100)).is_ok());
        assert!(limiter.attempt("bob", ip(5)).is_ok());

        limiter.reset("ana");
        assert!(limiter.attempt("ana", ip(5)).is_ok());
    }

    #[test]
    fn success_does_not_clear_shared_counts() {
        let limiter = limiter(MINUTE);
        for _ in 0..2 {
            limiter.attempt("victim", ip(1)).unwrap();
        }
        limiter.attempt("attacker", ip(1)).unwrap();
        limiter.succeeded("attacker", ip(1));
        limiter.attempt("other", ip(1)).unwrap();
        assert!(limiter.attempt("other", ip(1)).is_err());
    }

    #[test]
    fn without_an_address_the_account_is_limited() {
        let limiter = limiter(MINUTE);
        for _ in 0..2 {
            limiter.attempt("ana", None).unwrap();
        }
        assert!(limiter.attempt("ana", None).is_err());
        assert!(limiter.attempt("ana", ip(1)).is_ok());
    }

    #[test]
    fn failures_expire() {
        let limiter = limiter(Duration::ZERO);
        for _ in 0..5 {
            assert!(limiter.attempt("ana", ip(1)).is_ok());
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
        for (header, expected) in [
            ("1.2.3.4:567", "1.2.3.4"),
            ("[2001:db8::1]:567", "2001:db8::1"),
        ] {
            let req = TestRequest::default()
                .insert_header(("X-Forwarded-For", header))
                .to_http_request();
            assert_eq!(client_ip(&req, true), Some(expected.parse().unwrap()));
        }
    }

    #[test]
    fn counts_proxies_from_the_end() {
        let find = |headers: &[&'static str], proxies| {
            let mut req = TestRequest::default().peer_addr("10.0.0.1:99".parse().unwrap());
            for header in headers {
                req = req.append_header(("X-Forwarded-For", *header));
            }
            let found = client_ip_behind(&req.to_http_request(), proxies);
            found.map(|ip| ip.to_string())
        };
        let forged = "6.6.6.6, 1.2.3.4, 10.0.0.2";
        for (headers, proxies, expected) in [
            (&[forged][..], 0, Some("10.0.0.1")),
            (&[forged], 1, Some("10.0.0.2")),
            (&[forged], 2, Some("1.2.3.4")),
            // Each proxy may add a header of its own.
            (&["6.6.6.6, 1.2.3.4", "10.0.0.2"], 2, Some("1.2.3.4")),
            (&["6.6.6.6", "1.2.3.4", "10.0.0.2"], 2, Some("1.2.3.4")),
            // One proxy was skipped
            (&["1.2.3.4"], 2, Some("1.2.3.4")),
            (&["nonsense, 10.0.0.2"], 2, None),
            (&[], 2, None),
        ] {
            assert_eq!(find(headers, proxies).as_deref(), expected, "{headers:?}");
        }
    }
}
