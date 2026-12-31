//! Sends emails over SMTP, for example with Google.

use std::time::Duration;

use actix_web::rt::time::timeout;
use async_trait::async_trait;
use lettre::message::header::ContentType;
use lettre::message::header::{Header, HeaderName, HeaderValue};
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::extension::ClientId;
use lettre::{Address, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use uuid::Uuid;

use crate::emails::html::{OPENS, check_link};
use crate::{AuthError, EmailContent, EmailFile, MailError, SendEmail};

/// For the whole email, from connecting to the last answer.
const TIMEOUT: Duration = Duration::from_secs(30);

/// The port where the connection is encrypted from the start.
const TLS_PORT: u16 = 465;

/// What [`SmtpSender`] needs, from the service that sends your emails.
///
/// Not printable with `{:?}`, because it contains the password.
#[derive(Clone, Copy)]
pub struct SmtpSettings<'a> {
    /// Such as `smtp.gmail.com`.
    pub host: &'a str,
    /// 587 for most services, or 465.
    pub port: u16,
    pub username: &'a str,
    /// With Google, an app password and not the one of the account.
    pub password: &'a str,
    /// Who the emails are from: `no-reply@example.com` or `My App <no-reply@example.com>`.
    pub sender: &'a str,
}

/// Sends emails over SMTP. Use it with
/// [`AppMailer`](crate::AppMailer).
///
/// The connection is always encrypted, and an email is not sent if it cannot be. The
/// exception is a server on `localhost`, for tests. It can also go without a username
/// and password.
pub struct SmtpSender {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    sender: Mailbox,
}

impl SmtpSender {
    /// Fails with [`AuthError::Setup`] if a setting is missing or wrong. Does not connect yet.
    pub fn new(settings: SmtpSettings<'_>) -> Result<Self, AuthError> {
        Self::build(settings, !is_local(settings.host))
    }

    fn build(settings: SmtpSettings<'_>, encrypt: bool) -> Result<Self, AuthError> {
        let problem = |text: &str| AuthError::setup(format!("SMTP: {text}"));
        let SmtpSettings {
            host,
            port,
            username,
            password,
            sender,
        } = settings;

        if host.trim().is_empty() {
            return Err(problem("the host is empty"));
        }
        let sender: Mailbox = sender
            .parse()
            .map_err(|_| problem("the sender is not an email address"))?;

        type Transport = AsyncSmtpTransport<Tokio1Executor>;
        let builder = match (encrypt, port) {
            (false, _) => Ok(Transport::builder_dangerous(host)),
            (true, TLS_PORT) => Transport::relay(host),
            (true, _) => Transport::starttls_relay(host),
        };
        let mut builder = builder
            .map_err(|err| problem(&err.to_string()))?
            .port(port)
            .timeout(Some(TIMEOUT))
            .hello_name(ClientId::Domain(sender.email.domain().to_owned()));

        match (username.is_empty(), password.is_empty()) {
            (false, false) => {
                builder = builder.credentials(Credentials::new(username.into(), password.into()));
            }
            (true, true) if is_local(host) => {}
            _ => return Err(problem("the username or the password is empty")),
        }

        Ok(Self {
            transport: builder.build(),
            sender,
        })
    }

    fn write(&self, to: &str, email: &EmailContent) -> Result<Message, MailError> {
        let to: Address = to
            .parse()
            .map_err(|_| MailError::permanent("the recipient is not an email address"))?;
        let from = match &email.from {
            Some(from) => read_mailbox(from)?,
            None => self.sender.clone(),
        };
        let id = format!("<{}@{}>", Uuid::now_v7(), from.email.domain());
        let mut builder = Message::builder()
            .from(from)
            .to(Mailbox::new(None, to))
            .subject(email.subject.as_str())
            .message_id(Some(id));
        if let Some(reply_to) = &email.reply_to {
            builder = builder.reply_to(read_mailbox(reply_to)?);
        }
        if let Some(link) = &email.unsubscribe {
            let link = check_link("the unsubscribe link", link, &OPENS)?;
            if link.scheme() == "https" {
                builder = builder.header(UnsubscribeWithPost);
            }
            builder = builder.header(Unsubscribe(format!("<{link}>")));
        }

        let (photos, files): (Vec<_>, Vec<_>) = email.files.iter().partition(|file| file.in_html);
        let text = SinglePart::plain(email.text.clone());
        let html = email.html.as_ref().map(|html| {
            let html = SinglePart::html(html.clone());
            // The reader's program shows the last one that it can.
            let either = MultiPart::alternative().singlepart(text.clone());
            if photos.is_empty() {
                return Ok(either.singlepart(html));
            }
            let mut page = MultiPart::related().singlepart(html);
            for photo in photos {
                let id = photo.name.clone();
                let part = Attachment::new_inline_with_name(id.clone(), id);
                page = page.singlepart(write_file(part, photo)?);
            }
            Ok(either.multipart(page))
        });
        let html = html.transpose()?;
        let written = if files.is_empty() {
            match html {
                Some(html) => builder.multipart(html),
                None => builder.singlepart(text),
            }
        } else {
            let mut all = match html {
                Some(html) => MultiPart::mixed().multipart(html),
                None => MultiPart::mixed().singlepart(text),
            };
            for file in files {
                let part = Attachment::new(file.name.clone());
                all = all.singlepart(write_file(part, file)?);
            }
            builder.multipart(all)
        };
        written.map_err(|err| MailError::permanent(format!("could not write the email: {err}")))
    }
}

#[async_trait]
impl SendEmail for SmtpSender {
    /// `Ok` means that the server took it. It can still end up in spam, or come back.
    async fn send(&self, to: &str, email: &EmailContent) -> Result<(), MailError> {
        let email = self.write(to, email)?;
        match timeout(TIMEOUT, self.transport.send(email)).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(err)) => {
                let permanent = err.is_permanent() || err.is_client() || err.is_tls();
                let mut problem = MailError::temporary(format!("SMTP: {err}"));
                problem.temporary = !permanent;
                Err(problem)
            }
            Err(_) => Err(MailError::temporary("SMTP: the server took too long")),
        }
    }
}

fn read_mailbox(address: &str) -> Result<Mailbox, MailError> {
    let problem = |_| MailError::permanent("the sender or reply address is not an email address");
    address.parse().map_err(problem)
}

fn write_file(part: Attachment, file: &EmailFile) -> Result<SinglePart, MailError> {
    file.check()?;
    let kind = ContentType::parse(file.content_type());
    let kind = kind.map_err(|err| MailError::permanent(err.to_string()))?;
    Ok(part.body(file.data.to_vec(), kind))
}

/// For the unsubscribe button of email programs.
#[derive(Clone)]
struct Unsubscribe(String);

impl Header for Unsubscribe {
    fn name() -> HeaderName {
        HeaderName::new_from_ascii_str("List-Unsubscribe")
    }

    fn parse(value: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Ok(Self(value.to_string()))
    }

    fn display(&self) -> HeaderValue {
        HeaderValue::new(Self::name(), self.0.clone())
    }
}

/// Lets the button work without opening a page. Gmail expects it.
#[derive(Clone)]
struct UnsubscribeWithPost;

impl Header for UnsubscribeWithPost {
    fn name() -> HeaderName {
        HeaderName::new_from_ascii_str("List-Unsubscribe-Post")
    }

    fn parse(_: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Ok(Self)
    }

    fn display(&self) -> HeaderValue {
        HeaderValue::new(Self::name(), "List-Unsubscribe=One-Click".into())
    }
}

fn is_local(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};

    use super::*;

    fn plain(subject: &str, text: &str) -> EmailContent {
        EmailContent::new(subject, text)
    }

    const LOCAL: SmtpSettings<'static> = SmtpSettings {
        host: "127.0.0.1",
        port: 587,
        username: "ana",
        password: "app password",
        sender: "My App <no-reply@example.com>",
    };

    /// Takes one connection and returns everything it was told. Refuses emails to `nobody`.
    fn fake_server() -> (u16, JoinHandle<String>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let mut told = String::new();
            let mut in_email = false;
            stream.write_all(b"220 fake\r\n").unwrap();

            while let Some(Ok(line)) = lines.next() {
                told.push_str(&line);
                told.push('\n');
                let answer = match line.split([' ', ':']).next().unwrap_or_default() {
                    "." => {
                        in_email = false;
                        "250 taken"
                    }
                    _ if in_email => continue,
                    "EHLO" => "250-fake\r\n250 AUTH PLAIN",
                    "AUTH" => "235 welcome",
                    "RCPT" if line.contains("nobody") => "550 no such user",
                    "DATA" => {
                        in_email = true;
                        "354 go on"
                    }
                    "QUIT" => "221 bye",
                    _ => "250 ok",
                };
                if stream
                    .write_all(format!("{answer}\r\n").as_bytes())
                    .is_err()
                    || line == "QUIT"
                {
                    break;
                }
            }
            told
        });
        (port, server)
    }

    fn problem(settings: SmtpSettings<'_>) -> String {
        SmtpSender::new(settings)
            .err()
            .unwrap()
            .into_setup_problem()
    }

    #[actix_web::test]
    async fn sends_an_email() {
        let (port, server) = fake_server();
        let sender = SmtpSender::new(SmtpSettings { port, ..LOCAL }).unwrap();

        sender
            .send(
                "bob@example.com",
                &plain("Confirm your email", "Your code is 123456"),
            )
            .await
            .unwrap();

        let told = server.join().unwrap();
        for expected in [
            "EHLO example.com\n",
            "AUTH PLAIN",
            "MAIL FROM:<no-reply@example.com>",
            "RCPT TO:<bob@example.com>",
            "From: \"My App\" <no-reply@example.com>\n",
            "To: bob@example.com\n",
            "Subject: Confirm your email\n",
            "Message-ID: <",
            "Date: ",
            "\nYour code is 123456\n",
        ] {
            assert!(told.contains(expected), "no {expected:?} in {told}");
        }
    }

    #[actix_web::test]
    async fn a_local_server_needs_no_password() {
        let (port, server) = fake_server();
        let settings = SmtpSettings {
            port,
            username: "",
            password: "",
            ..LOCAL
        };

        let sender = SmtpSender::new(settings).unwrap();
        sender
            .send("bob@example.com", &plain("Hi", "Hi"))
            .await
            .unwrap();

        assert!(!server.join().unwrap().contains("AUTH"));
    }

    #[actix_web::test]
    async fn says_why_the_server_refused() {
        let (port, server) = fake_server();
        let sender = SmtpSender::new(SmtpSettings { port, ..LOCAL }).unwrap();

        let err = sender
            .send("nobody@example.com", &plain("Hi", "secret text"))
            .await
            .unwrap_err();
        assert!(!err.temporary);
        let err = err.to_string();

        assert!(err.contains("no such user"), "{err}");
        assert!(!err.contains("secret text") && !err.contains(LOCAL.password));
        assert!(!server.join().unwrap().contains("secret text"));
    }

    #[actix_web::test]
    async fn sends_nothing_without_encryption() {
        let (port, server) = fake_server();
        let sender = SmtpSender::build(SmtpSettings { port, ..LOCAL }, true).unwrap();

        assert!(
            sender
                .send("bob@example.com", &plain("Hi", "Hi"))
                .await
                .is_err()
        );

        let told = server.join().unwrap();
        assert!(!told.contains("AUTH") && !told.contains("MAIL"), "{told}");
    }

    #[test]
    fn a_subject_cannot_add_headers() {
        let sender = SmtpSender::new(LOCAL).unwrap();

        let email = sender
            .write(
                "bob@example.com",
                &plain("Hi\r\nBcc: eve@example.com", "Hi"),
            )
            .unwrap();

        let email = String::from_utf8(email.formatted()).unwrap();
        assert!(!email.contains("\nBcc:"), "{email}");
    }

    #[test]
    fn refuses_bad_recipients() {
        let sender = SmtpSender::new(LOCAL).unwrap();
        for to in [
            "",
            "bob",
            "bob@example.com, eve@example.com",
            "bob@example.com\r\nBcc: eve@example.com",
        ] {
            assert!(sender.write(to, &plain("Hi", "Hi")).is_err(), "{to:?}");
        }
    }

    #[test]
    fn refuses_bad_settings() {
        let host = "smtp.example.com";
        assert!(SmtpSender::new(SmtpSettings { host, ..LOCAL }).is_ok());
        assert!(problem(SmtpSettings { host: "", ..LOCAL }).contains("host"));
        let sender = "My App";
        assert!(problem(SmtpSettings { sender, ..LOCAL }).contains("sender"));
        let password = "";
        assert!(problem(SmtpSettings { password, ..LOCAL }).contains("password"));
        let no_login = SmtpSettings {
            host,
            username: "",
            password: "",
            ..LOCAL
        };
        assert!(problem(no_login).contains("password"));
    }

    #[test]
    fn html_comes_with_its_text() {
        let mut content = plain("Hi", "Hello");
        content.html = Some("<p>Hello</p>".into());
        let sender = SmtpSender::new(LOCAL).unwrap();
        let email = sender.write("bob@example.com", &content).unwrap();
        let email = String::from_utf8(email.formatted()).unwrap();
        assert!(email.contains("multipart/alternative"), "{email}");
        // The last one is preferred.
        let (text, html) = email.split_once("text/html").unwrap();
        assert!(text.contains("text/plain") && text.contains("\r\nHello\r\n"));
        assert!(html.contains("<p>Hello</p>"));
    }

    fn written(content: &EmailContent) -> String {
        let sender = SmtpSender::new(LOCAL).unwrap();
        let email = sender.write("bob@example.com", content).unwrap();
        String::from_utf8(email.formatted()).unwrap()
    }

    #[test]
    fn puts_photos_with_the_html_and_files_after_it() {
        let mut content = plain("Hi", "Hello");
        content.html = Some("<img src=\"cid:a.png\">".into());
        content.files = vec![
            EmailFile::attached("bill.pdf", b"pdf"),
            EmailFile::in_html("a.png", b"png"),
        ];
        let email = written(&content);
        let mut rest = email.as_str();
        for expected in [
            "multipart/mixed",
            "multipart/alternative",
            "text/plain",
            "multipart/related",
            "text/html",
            "Content-ID: <a.png>",
            "Content-Disposition: inline",
            "image/png",
            "Content-Disposition: attachment; filename=\"bill.pdf\"",
            "application/pdf",
        ] {
            let found = rest.split_once(expected);
            rest = found
                .unwrap_or_else(|| panic!("no {expected} in {email}"))
                .1;
        }
        // A file without HTML
        content.html = None;
        content.files.truncate(1);
        assert!(written(&content).contains("bill.pdf"));
        content.files = vec![EmailFile::in_html("a b.png", b"x")];
        content.html = Some(String::new());
        let sender = SmtpSender::new(LOCAL).unwrap();
        assert!(sender.write("bob@example.com", &content).is_err());
    }

    #[test]
    fn writes_other_addresses_and_the_unsubscribe_button() {
        let mut content = plain("Hi", "Hello");
        assert!(!written(&content).contains("List-Unsubscribe"));
        content.from = Some("News <news@mail.example.com>".into());
        content.reply_to = Some("help@example.com".into());
        let link = format!("https://example.com/stop?user={}", "x".repeat(100));
        content.unsubscribe = Some(link.clone());
        let email = written(&content);
        for expected in [
            "From: News <news@mail.example.com>\r\n",
            "Reply-To: help@example.com\r\n",
            "@mail.example.com>\r\n",
            "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
        ] {
            assert!(email.contains(expected), "no {expected} in {email}");
        }
        // Long lines can continue on the next one.
        let unfolded = email.replace("\r\n ", " ");
        assert!(unfolded.contains(&format!("<{link}>\r\n")), "{email}");

        content.unsubscribe = Some("mailto:stop@example.com".into());
        assert!(!written(&content).contains("One-Click"));
        content.from = Some("News".into());
        let sender = SmtpSender::new(LOCAL).unwrap();
        assert!(sender.write("bob@example.com", &content).is_err());
    }

    #[actix_web::test]
    async fn an_unreachable_server_is_a_temporary_error() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let sender = SmtpSender::new(SmtpSettings { port, ..LOCAL }).unwrap();
        let sent = sender.send("bob@example.com", &plain("Hi", "Hi")).await;
        assert!(sent.unwrap_err().temporary);
    }
}
