//! An email that is ready to send.

use std::borrow::Cow;

use crate::MailError;

/// An email that is ready to send. [`EmailBuilder`](crate::EmailBuilder) writes one for you, or
/// fill it in yourself to control the whole page:
///
/// ```
/// use smith_auth::EmailContent;
///
/// let mut email = EmailContent::new("Welcome", "Hello Ana");
/// email.html = Some("<!DOCTYPE html><html><body><h1>Hello Ana</h1></body></html>".into());
/// ```
///
/// Not printable with `{:?}`, because it can contain secrets.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct EmailContent {
    pub subject: String,
    /// For programs that do not show HTML.
    pub text: String,
    /// A complete page. `None` sends the text only.
    pub html: Option<String>,
    pub files: Vec<EmailFile>,
    /// Who it is from, if not the sender of the settings: `news@example.com` or
    /// `My App <news@example.com>`. Your email service has to allow it.
    pub from: Option<String>,
    /// Where answers go, if not to the sender.
    pub reply_to: Option<String>,
    /// For the unsubscribe button that Gmail and Outlook show next to the sender. See
    /// [`EmailBuilder::unsubscribe`](crate::EmailBuilder::unsubscribe).
    pub unsubscribe: Option<String>,
}

impl EmailContent {
    pub fn new(subject: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            subject: subject.into(),
            text: text.into(),
            html: None,
            files: Vec::new(),
            from: None,
            reply_to: None,
            unsubscribe: None,
        }
    }
}

/// A file inside an email.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct EmailFile {
    /// Such as `invoice.pdf`. The end tells what kind of file it is.
    pub name: String,
    pub data: Cow<'static, [u8]>,
    /// Whether it is a photo that the HTML shows, and not an attached file.
    pub in_html: bool,
}

impl EmailFile {
    /// A file that the reader can open or save, such as an invoice.
    pub fn attached(name: impl Into<String>, data: impl Into<Cow<'static, [u8]>>) -> Self {
        Self {
            name: name.into(),
            data: data.into(),
            in_html: false,
        }
    }

    /// A photo that your HTML shows with `<img src="cid:shoes.jpg">`. Use only letters,
    /// digits, `.`, `-` and `_` in its name.
    pub fn in_html(name: impl Into<String>, data: impl Into<Cow<'static, [u8]>>) -> Self {
        Self {
            in_html: true,
            ..Self::attached(name, data)
        }
    }

    /// Its kind, such as `image/png`.
    pub fn content_type(&self) -> &'static str {
        let end = self.name.rsplit_once('.').map_or("", |(_, end)| end);
        match end.to_ascii_lowercase().as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "pdf" => "application/pdf",
            "txt" => "text/plain",
            "csv" => "text/csv",
            "ics" => "text/calendar",
            "zip" => "application/zip",
            _ => "application/octet-stream",
        }
    }

    pub(super) fn check(&self) -> Result<(), MailError> {
        let simple = |c: char| c.is_ascii_alphanumeric() || ".-_".contains(c);
        let problem = if self.name.is_empty() || self.name.contains(char::is_control) {
            "a file needs a name"
        } else if self.in_html && !self.name.chars().all(simple) {
            "the name of a photo can only have letters, digits, `.`, `-` and `_`"
        } else {
            return Ok(());
        };
        Err(MailError::permanent(format!("{problem}: {:?}", self.name)))
    }
}

/// The name and the address in `My App <no-reply@example.com>`. The name can be missing.
///
/// `None` if it does not look like one address. The service checks the rest.
pub(super) fn split_address(text: &str) -> Option<(Option<&str>, &str)> {
    let text = text.trim();
    let (name, address) = match text.strip_suffix('>') {
        Some(text) => {
            let (name, address) = text.rsplit_once('<')?;
            let name = name.trim().trim_matches('"');
            (Some(name).filter(|name| !name.is_empty()), address)
        }
        None => (None, text),
    };
    let strange = |c: char| c.is_whitespace() || c.is_control() || "<>,;".contains(c);
    let (user, domain) = address.rsplit_once('@')?;
    let fine = !address.contains(strange) && !user.is_empty() && !domain.is_empty();
    let fine = fine && !name.is_some_and(|name| name.contains(char::is_control));
    fine.then_some((name, address))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_addresses() {
        let bare = Some((None, "a@b.c"));
        assert_eq!(split_address("a@b.c"), bare);
        assert_eq!(split_address("<a@b.c>"), bare);
        let named = Some((Some("My App"), "a@b.c"));
        assert_eq!(split_address("My App <a@b.c>"), named);
        assert_eq!(split_address("\"My App\" <a@b.c>"), named);
        for wrong in [
            "",
            "a",
            "@b.c",
            "a@",
            "a@b.c, d@e.f",
            "A\nB <a@b.c>",
            "A a@b.c",
        ] {
            assert_eq!(split_address(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn checks_the_names_of_files() {
        assert!(EmailFile::attached("Año 2026.pdf", b"x").check().is_ok());
        assert!(EmailFile::in_html("red-shoes_1.jpg", b"x").check().is_ok());
        assert!(EmailFile::attached("", b"x").check().is_err());
        assert!(EmailFile::attached("a\r\nb", b"x").check().is_err());
        assert!(EmailFile::in_html("a\">.png", b"x").check().is_err());
        let kind = |name: &str| EmailFile::attached(name, vec![1]).content_type();
        assert_eq!(kind("A.JPG"), "image/jpeg");
        assert_eq!(kind("file"), "application/octet-stream");
    }
}
