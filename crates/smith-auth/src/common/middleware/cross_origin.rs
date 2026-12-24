use std::rc::Rc;

use actix_web::{
    dev::ServiceRequest,
    http::{Method, header},
};

use super::gate::{Gate, impl_gate_middleware};
use crate::AuthError;

/// Actix Web middleware that stops other websites from acting as a logged-in
/// user (CSRF). Needed with cookie sessions, not with `Authorization` headers.
///
/// Browsers say where a request comes from, in `Sec-Fetch-Site` and `Origin`.
/// Requests that change something, and WebSocket connections, are rejected if
/// that is another origin. Clients that are not browsers send neither and are
/// allowed: they have no user's cookies to abuse.
///
/// `GET` and `HEAD` handlers must not change anything, as these are always allowed.
#[derive(Clone, Default)]
pub struct CrossOriginProtection {
    allowed: Rc<Vec<String>>,
}

impl CrossOriginProtection {
    /// Accepts requests from the server's own origin, and from `allowed_origins`
    /// such as `https://app.example.com`.
    pub fn new<T: Into<String>>(allowed_origins: impl IntoIterator<Item = T>) -> Self {
        Self {
            allowed: Rc::new(allowed_origins.into_iter().map(Into::into).collect()),
        }
    }

    fn permits(&self, req: &ServiceRequest) -> bool {
        let header = |name: &str| req.headers().get(name).map(|v| v.to_str().unwrap_or(""));
        let websocket =
            header("Upgrade").is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
        let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
        if safe && !websocket {
            return true;
        }

        let origin = header(header::ORIGIN.as_str());
        if origin.is_some_and(|origin| self.allowed.iter().any(|a| a == origin)) {
            return true;
        }
        match (header("Sec-Fetch-Site"), origin) {
            (Some(site), _) => matches!(site, "same-origin" | "none"),
            (None, None) => true,
            // Older browsers: compare with the host the request was sent to.
            (None, Some(origin)) => origin
                .split_once("://")
                .is_some_and(|(_, host)| Some(host) == header(header::HOST.as_str())),
        }
    }
}

impl Gate for CrossOriginProtection {
    async fn check(&self, req: &ServiceRequest) -> Result<(), AuthError> {
        if self.permits(req) {
            Ok(())
        } else {
            Err(AuthError::Forbidden("cross-origin request rejected".into()))
        }
    }
}

impl_gate_middleware!(CrossOriginProtection);

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::test::TestRequest;

    fn permits(method: Method, headers: &[(&'static str, &'static str)]) -> bool {
        let mut req = TestRequest::default()
            .method(method)
            .insert_header(("Host", "api.test:8080"));
        for header in headers {
            req = req.insert_header(*header);
        }
        CrossOriginProtection::new(["http://web.test"]).permits(&req.to_srv_request())
    }

    #[test]
    fn rejects_changes_from_other_origins() {
        let evil = ("Origin", "http://evil.test");
        let allowed = ("Origin", "http://web.test");
        let own = ("Origin", "http://api.test:8080");
        let cross = ("Sec-Fetch-Site", "cross-site");

        assert!(permits(Method::GET, &[evil, cross]));
        assert!(permits(Method::POST, &[]));
        assert!(permits(Method::POST, &[own]));
        assert!(permits(
            Method::POST,
            &[own, ("Sec-Fetch-Site", "same-origin")]
        ));
        assert!(permits(Method::POST, &[allowed, cross]));

        assert!(!permits(Method::POST, &[evil]));
        assert!(!permits(Method::DELETE, &[evil, cross]));
        assert!(!permits(Method::POST, &[("Sec-Fetch-Site", "same-site")]));
        assert!(!permits(Method::POST, &[("Origin", "null")]));
        assert!(!permits(Method::GET, &[evil, ("Upgrade", "websocket")]));
    }
}
