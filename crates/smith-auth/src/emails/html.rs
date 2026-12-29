//! Keeps values from adding HTML or harmful links to an email.

use url::Url;

use crate::MailError;

/// So that a username cannot add links or images to an email.
pub(super) fn escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            c => escaped.push(c),
        }
    }
    escaped
}

/// Escapes a text and keeps its lines.
pub(super) fn escape_lines(value: &str) -> String {
    escape(value).replace("\r\n", "\n").replace('\n', "<br>")
}

/// Fails unless a link has one of the `schemes`, so never for `javascript:`.
///
/// The error does not show the link, because it can contain a secret.
pub(super) fn check_link(what: &str, link: &str, schemes: &[&str]) -> Result<Url, MailError> {
    let strange = |c: char| c.is_whitespace() || c.is_control();
    Url::parse(link)
        .ok()
        .filter(|url| !link.contains(strange) && schemes.contains(&url.scheme()))
        .ok_or_else(|| {
            let schemes = schemes.join(": or ");
            MailError::permanent(format!("{what} must be a link that starts with {schemes}:"))
        })
}

pub(super) const WEB: [&str; 2] = ["https", "http"];
/// What a reader can open.
pub(super) const OPENS: [&str; 4] = ["https", "http", "mailto", "tel"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_everything_that_html_uses() {
        let escaped = escape_lines("<a href='x'>&\"\r\nb\nc");
        assert_eq!(escaped, "&lt;a href=&#39;x&#39;&gt;&amp;&quot;<br>b<br>c");
    }

    #[test]
    fn refuses_harmful_links() {
        for link in ["https://a.b/c?d=e", "http://localhost:3000", "mailto:a@b.c"] {
            assert!(check_link("it", link, &OPENS).is_ok(), "{link}");
        }
        for link in [
            "",
            "/login",
            "example.com",
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "java\nscript:alert(1)",
            "data:text/html,secret",
            "https://a.b/ c",
        ] {
            let err = check_link("it", link, &OPENS).unwrap_err().to_string();
            assert!(!err.contains("secret"), "{err}");
        }
    }
}
