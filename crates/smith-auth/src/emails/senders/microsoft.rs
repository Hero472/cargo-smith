//! Sends emails from Microsoft 365, with Microsoft Graph.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use reqwest::{Client, StatusCode, Url, redirect};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::common::lock;
use crate::emails::content::split_address;
use crate::emails::html::{OPENS, check_link};
use crate::{AuthError, EmailContent, EmailFile, MailError, SendEmail};

const LOGIN: &str = "https://login.microsoftonline.com";
const GRAPH: &str = "https://graph.microsoft.com";

/// The property of Exchange that becomes the header `List-Unsubscribe`.
const UNSUBSCRIBE: &str = "String 0x1045";

/// For each request.
const TIMEOUT: Duration = Duration::from_secs(15);

/// Tokens are renewed this many seconds before they expire.
const RENEW_EARLY: u64 = 60;

/// What [`MicrosoftSender`] needs, from the app that you registered in Microsoft Entra.
///
/// Not printable with `{:?}`, because it contains the secret.
#[derive(Clone, Copy)]
pub struct MicrosoftSettings<'a> {
    /// The "Directory (tenant) ID".
    pub tenant_id: &'a str,
    /// The "Application (client) ID".
    pub client_id: &'a str,
    /// The value of a client secret, not its ID.
    pub client_secret: &'a str,
    /// The mailbox that the emails are from, such as `no-reply@example.com`.
    pub sender: &'a str,
}

/// Sends emails from a work or school account of Microsoft 365. Use it with
/// [`AppMailer`](crate::AppMailer).
///
/// It uses Microsoft Graph and not SMTP, because Microsoft is turning off SMTP with a
/// password. The app needs the application permission `Mail.Send`, approved by an
/// administrator. Personal accounts, such as `@outlook.com`, cannot send this way.
pub struct MicrosoftSender {
    client: Client,
    token_url: Url,
    graph_url: Url,
    sender: String,
    client_id: String,
    client_secret: String,
    token: Mutex<Option<AccessToken>>,
}

struct AccessToken {
    value: String,
    renew_at: Instant,
}

#[derive(Default, Deserialize)]
struct TokenAnswer {
    access_token: Option<String>,
    expires_in: Option<u64>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Default, Deserialize)]
struct GraphAnswer {
    #[serde(default)]
    error: GraphError,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GraphError {
    code: String,
    message: String,
}

impl MicrosoftSender {
    /// Fails with [`AuthError::Setup`] if a setting is missing or wrong. Does not connect yet.
    pub fn new(settings: MicrosoftSettings<'_>) -> Result<Self, AuthError> {
        Self::at(settings, LOGIN, GRAPH)
    }

    fn at(settings: MicrosoftSettings<'_>, login: &str, graph: &str) -> Result<Self, AuthError> {
        let problem = |text: &str| AuthError::setup(format!("Microsoft: {text}"));
        let MicrosoftSettings {
            tenant_id,
            client_id,
            client_secret,
            sender,
        } = settings;

        for (name, value) in [
            ("tenant ID", tenant_id),
            ("client ID", client_id),
            ("client secret", client_secret),
        ] {
            if value.trim().is_empty() {
                return Err(problem(&format!("the {name} is empty")));
            }
        }
        if !is_address(sender) {
            return Err(problem(
                "the sender must be an email address, without a name",
            ));
        }

        let url = |base: &str, path: &[&str]| -> Result<Url, AuthError> {
            let mut url = Url::parse(base).map_err(|err| problem(&err.to_string()))?;
            url.path_segments_mut()
                .map_err(|()| problem("the address cannot have a path"))?
                .pop_if_empty()
                .extend(path);
            Ok(url)
        };
        let client = Client::builder()
            .timeout(TIMEOUT)
            // A redirect could send the secret somewhere else.
            .redirect(redirect::Policy::none())
            .user_agent("smith-auth")
            .build()
            .map_err(|err| problem(&err.to_string()))?;

        Ok(Self {
            client,
            token_url: url(login, &[tenant_id, "oauth2", "v2.0", "token"])?,
            graph_url: url(graph, &["v1.0", "users"])?,
            sender: sender.to_owned(),
            client_id: client_id.to_owned(),
            client_secret: client_secret.to_owned(),
            token: Mutex::new(None),
        })
    }

    /// The saved token, or a new one if it is about to expire.
    async fn token(&self) -> Result<String, MailError> {
        if let Some(token) = &*lock(&self.token)
            && Instant::now() < token.renew_at
        {
            return Ok(token.value.clone());
        }

        let form = [
            ("client_id", self.client_id.as_str()),
            ("client_secret", self.client_secret.as_str()),
            ("scope", "https://graph.microsoft.com/.default"),
            ("grant_type", "client_credentials"),
        ];
        let response = self
            .client
            .post(self.token_url.clone())
            .form(&form)
            .send()
            .await
            .map_err(failed)?;
        let status = response.status();
        let answer: TokenAnswer = response.json().await.unwrap_or_default();
        let Some(value) = answer.access_token.filter(|_| status.is_success()) else {
            let code = answer.error.unwrap_or_default();
            let message = answer.error_description.unwrap_or_default();
            return Err(refused("the login", status, &code, &message));
        };

        let seconds = answer.expires_in.unwrap_or(0).saturating_sub(RENEW_EARLY);
        // At most a day, so that a strange answer cannot overflow the time.
        let lasts = Duration::from_secs(seconds.min(24 * 60 * 60));
        *lock(&self.token) = Some(AccessToken {
            value: value.clone(),
            renew_at: Instant::now() + lasts,
        });
        Ok(value)
    }
}

#[async_trait]
impl SendEmail for MicrosoftSender {
    /// `Ok` means that Microsoft took it. It can still end up in spam, or come back.
    async fn send(&self, to: &str, email: &EmailContent) -> Result<(), MailError> {
        if !is_address(to) {
            return Err(MailError::permanent(
                "the recipient is not an email address",
            ));
        }
        let EmailContent {
            subject,
            text,
            html,
            files,
            from,
            reply_to,
            unsubscribe,
        } = email;
        // It takes only one, and has no place for the other.
        let (kind, content) = match html {
            Some(html) => ("HTML", html),
            None => ("Text", text),
        };
        let mut message = json!({
            "subject": subject,
            "body": { "contentType": kind, "content": content },
            "toRecipients": [{ "emailAddress": { "address": to } }],
        });
        // The name that people see is the one of the mailbox.
        let from = match from {
            Some(from) => read_address(from)?.1,
            None => &self.sender,
        };
        if let Some(reply_to) = reply_to {
            let (name, address) = read_address(reply_to)?;
            message["replyTo"] = json!([{ "emailAddress": { "address": address, "name": name } }]);
        }
        if let Some(link) = unsubscribe {
            let link = check_link("the unsubscribe link", link, &OPENS)?;
            // Headers can only have names of your own, but this property becomes the right one.
            message["singleValueExtendedProperties"] =
                json!([{ "id": UNSUBSCRIBE, "value": format!("<{link}>") }]);
        }
        if !files.is_empty() {
            let files = files.iter().map(write_file);
            message["attachments"] = files.collect::<Result<Value, _>>()?;
        }
        // The links and codes in them are secret.
        let email = json!({ "message": message, "saveToSentItems": false });
        let mut send_url = self.graph_url.clone();
        if let Ok(mut path) = send_url.path_segments_mut() {
            path.extend([from, "sendMail"]);
        }

        let response = self
            .client
            .post(send_url)
            .bearer_auth(self.token().await?)
            .json(&email)
            .send()
            .await
            .map_err(failed)?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        // A permission that was just given needs a new token too.
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            *lock(&self.token) = None;
        }
        let GraphError { code, message } = response
            .json::<GraphAnswer>()
            .await
            .unwrap_or_default()
            .error;
        Err(refused("the email", status, &code, &message))
    }
}

/// Whether it looks like an address without a name. Microsoft checks the rest.
fn is_address(text: &str) -> bool {
    split_address(text).is_some_and(|(_, address)| address == text)
}

fn read_address(text: &str) -> Result<(Option<&str>, &str), MailError> {
    let problem = "the sender or reply address is not an email address";
    split_address(text).ok_or_else(|| MailError::permanent(problem))
}

fn write_file(file: &EmailFile) -> Result<Value, MailError> {
    file.check()?;
    Ok(json!({
        "@odata.type": "#microsoft.graph.fileAttachment",
        "name": file.name,
        "contentType": file.content_type(),
        "contentBytes": BASE64_STANDARD.encode(&file.data),
        "isInline": file.in_html,
        "contentId": file.in_html.then_some(&file.name),
    }))
}

fn failed(err: reqwest::Error) -> MailError {
    MailError::temporary(format!("Microsoft: {}", err.without_url()))
}

/// The first line of `message` says what is wrong. The others are IDs for support.
fn refused(what: &str, status: StatusCode, code: &str, message: &str) -> MailError {
    let message = message.lines().next().unwrap_or_default();
    let mut problem = MailError::permanent(format!(
        "Microsoft refused {what} ({status}): {code} {message}"
    ));
    let too_many = status == StatusCode::TOO_MANY_REQUESTS;
    problem.temporary = too_many || status.is_server_error();
    problem
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use actix_web::{App, HttpRequest, HttpResponse, HttpServer, web};

    use super::*;

    fn plain(subject: &str, text: &str) -> EmailContent {
        EmailContent::new(subject, text)
    }

    const SETTINGS: MicrosoftSettings<'static> = MicrosoftSettings {
        tenant_id: "my-tenant",
        client_id: "my-app",
        client_secret: "my-secret",
        sender: "no-reply@example.com",
    };

    /// What the fake server answers, and what it was asked.
    #[derive(Default)]
    struct Fake {
        expires_in: u64,
        tokens: Mutex<u32>,
        emails: Mutex<Vec<Value>>,
    }

    async fn token(
        fake: web::Data<Fake>,
        tenant: web::Path<String>,
        form: web::Form<HashMap<String, String>>,
    ) -> HttpResponse {
        assert_eq!(*tenant, "my-tenant");
        assert_eq!(form["client_id"], "my-app");
        assert_eq!(form["grant_type"], "client_credentials");
        assert_eq!(form["scope"], "https://graph.microsoft.com/.default");
        if form["client_secret"] != "my-secret" {
            return HttpResponse::BadRequest().json(json!({
                "error": "invalid_client",
                "error_description": "Invalid client secret provided.\r\nTrace ID: 1",
            }));
        }
        let mut tokens = lock(&fake.tokens);
        *tokens += 1;
        HttpResponse::Ok().json(json!({
            "token_type": "Bearer",
            "expires_in": fake.expires_in,
            "access_token": format!("token-{tokens}"),
        }))
    }

    async fn send_mail(
        fake: web::Data<Fake>,
        sender: web::Path<String>,
        request: HttpRequest,
        email: web::Json<Value>,
    ) -> HttpResponse {
        let from_news = email["message"]["subject"] == "News";
        let from = if from_news { "news" } else { "no-reply" };
        assert_eq!(*sender, format!("{from}@example.com"));
        let expected = format!("Bearer token-{}", lock(&fake.tokens));
        assert_eq!(
            request.headers().get("Authorization").unwrap(),
            expected.as_str()
        );
        let to = &email["message"]["toRecipients"][0]["emailAddress"]["address"];
        if to == "nobody@example.com" {
            return HttpResponse::Forbidden().json(json!({
                "error": { "code": "ErrorAccessDenied", "message": "Access is denied." },
            }));
        }
        if to == "broken@example.com" {
            return HttpResponse::BadGateway().body("<html>");
        }
        lock(&fake.emails).push(email.into_inner());
        HttpResponse::Accepted().finish()
    }

    async fn fake(
        expires_in: u64,
        settings: MicrosoftSettings<'_>,
    ) -> (Arc<Fake>, MicrosoftSender) {
        let fake = Arc::new(Fake {
            expires_in,
            ..Fake::default()
        });
        let data = web::Data::from(fake.clone());
        let server = HttpServer::new(move || {
            App::new()
                .app_data(data.clone())
                .route("/{tenant}/oauth2/v2.0/token", web::post().to(token))
                .route("/v1.0/users/{sender}/sendMail", web::post().to(send_mail))
        })
        .workers(1)
        .bind(("127.0.0.1", 0))
        .unwrap();
        let address = format!("http://{}", server.addrs()[0]);
        actix_web::rt::spawn(server.run());
        let sender = MicrosoftSender::at(settings, &address, &address).unwrap();
        (fake, sender)
    }

    #[actix_web::test]
    async fn sends_emails_with_one_token() {
        let (fake, sender) = fake(3599, SETTINGS).await;

        for to in ["bob@example.com", "eve@example.com"] {
            sender
                .send(to, &plain("Confirm", "Your code: 123"))
                .await
                .unwrap();
        }

        assert_eq!(*lock(&fake.tokens), 1);
        let emails = lock(&fake.emails);
        assert_eq!(emails.len(), 2);
        assert_eq!(
            emails[0],
            json!({
                "message": {
                    "subject": "Confirm",
                    "body": { "contentType": "Text", "content": "Your code: 123" },
                    "toRecipients": [{ "emailAddress": { "address": "bob@example.com" } }],
                },
                "saveToSentItems": false,
            })
        );
    }

    #[actix_web::test]
    async fn renews_a_token_that_is_about_to_expire() {
        let (fake, sender) = fake(RENEW_EARLY, SETTINGS).await;

        for _ in 0..2 {
            sender
                .send("bob@example.com", &plain("Hi", "Hi"))
                .await
                .unwrap();
        }

        assert_eq!(*lock(&fake.tokens), 2);
    }

    #[actix_web::test]
    async fn says_why_and_asks_for_a_new_token_when_refused() {
        let (fake, sender) = fake(3599, SETTINGS).await;

        let err = sender
            .send("nobody@example.com", &plain("Hi", "secret text"))
            .await;
        let err = err.unwrap_err();
        assert!(!err.temporary);
        let err = err.to_string();
        assert!(err.contains("ErrorAccessDenied Access is denied."), "{err}");
        assert!(!err.contains("secret text") && !err.contains("token-1"));

        sender
            .send("bob@example.com", &plain("Hi", "Hi"))
            .await
            .unwrap();
        assert_eq!(*lock(&fake.tokens), 2);
    }

    #[actix_web::test]
    async fn survives_an_answer_that_is_not_json() {
        let (_, sender) = fake(3599, SETTINGS).await;
        let err = sender.send("broken@example.com", &plain("Hi", "Hi")).await;
        let err = err.unwrap_err();
        assert!(err.temporary && err.to_string().contains("502"));
    }

    #[actix_web::test]
    async fn says_that_the_secret_is_wrong_without_showing_it() {
        let client_secret = "wrong-secret";
        let settings = MicrosoftSettings {
            client_secret,
            ..SETTINGS
        };
        let (fake, sender) = fake(3599, settings).await;

        let err = sender.send("bob@example.com", &plain("Hi", "Hi")).await;
        let err = err.unwrap_err().to_string();

        assert!(
            err.ends_with("invalid_client Invalid client secret provided."),
            "{err}"
        );
        assert!(!err.contains(client_secret));
        assert!(lock(&fake.emails).is_empty());
    }

    #[actix_web::test]
    async fn refuses_bad_recipients() {
        let (fake, sender) = fake(3599, SETTINGS).await;
        for to in [
            "",
            "bob",
            "@example.com",
            "Bob <bob@example.com>",
            "a@b.c,d@e.f",
        ] {
            assert!(sender.send(to, &plain("Hi", "Hi")).await.is_err(), "{to:?}");
        }
        assert_eq!(*lock(&fake.tokens), 0);
    }

    #[test]
    fn refuses_bad_settings() {
        let problem = |settings| {
            MicrosoftSender::new(settings)
                .err()
                .unwrap()
                .into_setup_problem()
        };
        assert!(MicrosoftSender::new(SETTINGS).is_ok());
        let tenant_id = "";
        assert!(
            problem(MicrosoftSettings {
                tenant_id,
                ..SETTINGS
            })
            .contains("tenant ID")
        );
        let client_id = " ";
        assert!(
            problem(MicrosoftSettings {
                client_id,
                ..SETTINGS
            })
            .contains("client ID")
        );
        let client_secret = "";
        assert!(
            problem(MicrosoftSettings {
                client_secret,
                ..SETTINGS
            })
            .contains("secret")
        );
        let sender = "My App <no-reply@example.com>";
        assert!(problem(MicrosoftSettings { sender, ..SETTINGS }).contains("sender"));
    }

    #[test]
    fn settings_cannot_change_the_address() {
        let tenant_id = "a/../b?c";
        let sender = MicrosoftSender::new(MicrosoftSettings {
            tenant_id,
            ..SETTINGS
        })
        .unwrap();
        let expected = "https://login.microsoftonline.com/a%2F..%2Fb%3Fc/oauth2/v2.0/token";
        assert_eq!(sender.token_url.as_str(), expected);
    }

    #[actix_web::test]
    async fn sends_the_html_if_there_is_one() {
        let (fake, sender) = fake(3599, SETTINGS).await;
        let mut content = plain("Hi", "Hello");
        content.html = Some("<p>Hello</p>".into());
        sender.send("bob@example.com", &content).await.unwrap();
        let body = &lock(&fake.emails)[0]["message"]["body"];
        let expected = json!({ "contentType": "HTML", "content": "<p>Hello</p>" });
        assert_eq!(*body, expected);
    }

    #[actix_web::test]
    async fn sends_files_other_addresses_and_the_unsubscribe_link() {
        let (fake, sender) = fake(3599, SETTINGS).await;
        let mut content = plain("News", "Hello");
        content.files = vec![
            EmailFile::in_html("a.png", b"abc"),
            EmailFile::attached("bill.pdf", b"abc"),
        ];
        content.from = Some("News <news@example.com>".into());
        content.reply_to = Some("Help <help@example.com>".into());
        content.unsubscribe = Some("https://example.com/stop".into());
        sender.send("bob@example.com", &content).await.unwrap();

        let message = &lock(&fake.emails)[0]["message"];
        let file = |name: &str, kind: &str, id: Option<&str>| {
            json!({
                "@odata.type": "#microsoft.graph.fileAttachment",
                "name": name, "contentType": kind, "contentBytes": "YWJj",
                "isInline": id.is_some(), "contentId": id,
            })
        };
        let files = json!([
            file("a.png", "image/png", Some("a.png")),
            file("bill.pdf", "application/pdf", None),
        ]);
        assert_eq!(message["attachments"], files);
        let reply = json!([{ "emailAddress": { "address": "help@example.com", "name": "Help" } }]);
        assert_eq!(message["replyTo"], reply);
        let link = json!([{ "id": "String 0x1045", "value": "<https://example.com/stop>" }]);
        assert_eq!(message["singleValueExtendedProperties"], link);
    }
}
