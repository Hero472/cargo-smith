//! Every route, with cookies and with tokens, and what an attacker would try.

use actix_web::cookie::Cookie;
use actix_web::http::Method;
use actix_web::test::{TestRequest, call_service, init_service, read_body};
use actix_web::{App, web};
use serde_json::{Value, json};

use super::AuthRoutes;
use crate::accounts::test_utils::{EMAIL, Inbox, PASSWORD, accounts};
use crate::providers::test_utils::setup_builder;
use crate::two_factor::code_of_now;
use crate::{
    Accounts, AccountsBuilder, AccountsConfig, AuthService, CurrentUser, MemoryTwoFactor,
    MemoryUsers, MemoryVerifications, Message, Permission, RequestLimits, RequirePermission, Role,
    SessionConfig, generate_secret,
};

mod personalization;

const NEW: &str = "battery staple";

/// With everything turned on.
fn everything(config: AccountsConfig) -> (Accounts, Inbox) {
    let (accounts, inbox) = everything_and(config);
    (accounts.build().unwrap(), inbox)
}

/// To turn on what only some tests need.
fn everything_and(config: AccountsConfig) -> (AccountsBuilder, Inbox) {
    let inbox = Inbox::default();
    let accounts = setup_builder(MemoryUsers::default(), config)
        .with_email(MemoryVerifications::default(), inbox.clone())
        .with_two_factor(MemoryTwoFactor::default(), "My App", &generate_secret());
    (accounts, inbox)
}

fn cookies(accounts: &Accounts) -> AuthRoutes {
    AuthRoutes::cookies(accounts.clone(), SessionConfig::default())
}

fn tokens(accounts: &Accounts) -> AuthRoutes {
    let auth = AuthService::new(generate_secret()).unwrap();
    AuthRoutes::tokens(accounts.clone(), auth)
}

const BOTH: [fn(&Accounts) -> AuthRoutes; 2] = [cookies, tokens];

/// A browser or an app, which keeps cookies and tokens.
#[derive(Clone)]
struct Client {
    auth: AuthRoutes,
    cookies: Vec<Cookie<'static>>,
    access_token: Option<String>,
    refresh_token: Option<String>,
    headers: Vec<(&'static str, &'static str)>,
}

struct Answer {
    status: u16,
    body: Value,
    /// Where it redirects to.
    location: String,
}

impl Answer {
    fn code(&self) -> (u16, &str) {
        (self.status, self.body["code"].as_str().unwrap_or(""))
    }
}

impl Client {
    fn new(auth: &AuthRoutes) -> Self {
        Self {
            auth: auth.clone(),
            cookies: vec![],
            access_token: None,
            refresh_token: None,
            headers: vec![],
        }
    }

    async fn send(&mut self, method: Method, path: &str, body: Option<Value>) -> Answer {
        let auth = &self.auth;
        let app = App::new()
            .service(web::scope("/auth").configure(auth.routes()))
            .service(
                web::scope("/notes")
                    .wrap(auth.login_required())
                    .default_service(web::to(|user: CurrentUser| async move { user.id })),
            )
            .service(
                web::scope("/close-account")
                    .wrap(auth.login_required().allow_unverified())
                    .default_service(web::to(async || "closed")),
            )
            .service(
                web::scope("/users")
                    .wrap(RequirePermission::new(Permission::VIEW_USERS))
                    .wrap(auth.login_required())
                    .default_service(web::to(async || "everyone")),
            );
        let app = init_service(app).await;
        let mut req = TestRequest::with_uri(path)
            .method(method)
            .peer_addr("10.0.0.1:1000".parse().unwrap());
        for cookie in &self.cookies {
            req = req.cookie(cookie.clone());
        }
        if let Some(token) = &self.access_token {
            req = req.insert_header(("Authorization", format!("Bearer {token}")));
        }
        for header in &self.headers {
            req = req.insert_header(*header);
        }
        if let Some(body) = body {
            req = req.set_json(body);
        }
        let response = call_service(&app, req.to_request()).await;

        for cookie in response.response().cookies() {
            self.cookies.retain(|c| c.name() != cookie.name());
            if !cookie.value().is_empty() {
                self.cookies.push(cookie.into_owned());
            }
        }
        let header = |name: &str| {
            let value = response.headers().get(name);
            value.map_or("", |v| v.to_str().unwrap()).to_string()
        };
        if path.starts_with("/auth") && response.status() != 404 {
            assert_eq!(header("Cache-Control"), "no-store", "{path}");
        }
        let (status, location) = (response.status().as_u16(), header("Location"));
        let body = read_body(response).await;
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        if let Some(token) = body["access_token"].as_str() {
            self.access_token = Some(token.into());
            self.refresh_token = body["refresh_token"].as_str().map(Into::into);
        }
        Answer {
            status,
            body,
            location,
        }
    }

    async fn get(&mut self, path: &str) -> Answer {
        self.send(Method::GET, path, None).await
    }

    async fn post(&mut self, path: &str, body: Value) -> Answer {
        self.send(Method::POST, path, Some(body)).await
    }

    async fn put(&mut self, path: &str, body: Value) -> Answer {
        self.send(Method::PUT, path, Some(body)).await
    }

    async fn register(&mut self) -> Answer {
        let ana = json!({ "username": "ana", "email": EMAIL, "password": PASSWORD });
        self.post("/auth/register", ana).await
    }

    async fn log_in(&mut self, password: &str) -> Answer {
        let form = json!({ "login": EMAIL, "password": password });
        self.post("/auth/login", form).await
    }

    /// Tokens keep what was true when they were made.
    async fn refresh(&mut self) {
        if let Some(token) = self.refresh_token.clone() {
            let answer = self.post("/auth/refresh", json!({ "refresh_token": token }));
            assert_eq!(answer.await.status, 200);
        }
    }

    fn is_logged_out(&self) -> bool {
        self.cookies.is_empty() && self.access_token.is_none()
    }
}

/// Ana, who has registered and verified her email.
async fn ana(auth: &AuthRoutes, inbox: &Inbox) -> Client {
    let mut ana = Client::new(auth);
    assert_eq!(ana.register().await.status, 201);
    let (_, code) = inbox.secrets(1).await;
    let answer = ana.post("/auth/verify/code", json!({ "code": code }));
    assert_eq!(answer.await.status, 204);
    ana.refresh().await;
    ana
}

async fn reset_token(inbox: &Inbox, count: usize) -> String {
    match inbox.wait_for(count).await.message {
        Message::ResetPassword { token } => token,
        _ => panic!("message {count} is not a reset"),
    }
}

// ---------- What users do ----------

#[actix_web::test]
async fn an_app_with_nothing_turned_on() {
    for mode in BOTH {
        let mut ana = Client::new(&mode(&accounts()));
        assert_eq!(ana.get("/notes").await.code(), (401, "unauthorized"));
        let registered = ana.register().await;
        assert_eq!(registered.status, 201);
        assert_eq!(registered.body["status"], "logged_in");
        // There is no way to verify the email, so it is not necessary.
        assert_eq!(ana.get("/notes").await.status, 200);

        let me = ana.get("/auth/me").await.body;
        assert_eq!(
            me,
            json!({
                "id": me["id"], "username": "ana", "email": EMAIL, "email_verified": false,
                "has_password": true, "role": "user", "permissions": [], "next_step": null,
            })
        );
        for path in ["/auth/verify", "/auth/two-factor/start", "/auth/login/code"] {
            assert_eq!(ana.post(path, json!({})).await.status, 404, "{path}");
        }
        assert_eq!(ana.get("/auth/providers").await.status, 404);

        for form in [
            json!({ "login": "ana", "password": PASSWORD }),
            json!({ "email": EMAIL, "password": PASSWORD }),
            json!({ "username": "ana", "password": PASSWORD }),
        ] {
            let mut phone = Client::new(&ana.auth);
            assert_eq!(phone.post("/auth/login", form).await.status, 200);
            assert_eq!(phone.get("/notes").await.status, 200);
        }
    }
}

#[actix_web::test]
async fn an_email_is_verified_before_anything_else() {
    for mode in BOTH {
        let (accounts, inbox) = everything(AccountsConfig::default());
        let mut ana = Client::new(&mode(&accounts));
        assert_eq!(ana.register().await.body["status"], "logged_in");
        let (token, code) = inbox.secrets(1).await;

        let unverified = (403, "email_not_verified");
        assert_eq!(ana.get("/notes").await.code(), unverified);
        for path in [
            "/auth/two-factor/start",
            "/auth/two-factor/confirm",
            "/auth/two-factor/disable",
            "/auth/providers/google/connect",
            "/auth/providers/google/disconnect",
        ] {
            let form = json!({ "password": PASSWORD, "code": "123456" });
            assert_eq!(ana.post(path, form).await.code(), unverified, "{path}");
        }
        let password = json!({ "current_password": PASSWORD, "new_password": NEW });
        assert_eq!(ana.put("/auth/password", password).await.code(), unverified);
        let username = json!({ "username": "eva" });
        assert_eq!(ana.put("/auth/username", username).await.code(), unverified);
        assert_eq!(ana.get("/close-account").await.status, 200);
        assert_eq!(ana.get("/auth/me").await.body["email_verified"], false);
        let resend = ana.post("/auth/verify/resend", json!({})).await;
        assert_eq!(resend.code(), (429, "too_many_attempts"));

        let form = json!({ "code": if code == "000000" { "111111" } else { "000000" } });
        assert_eq!(ana.post("/auth/verify/code", form).await.status, 400);
        // A code without a login is not enough.
        let mut nobody = Client::new(&ana.auth);
        let form = json!({ "code": code });
        assert_eq!(
            nobody.post("/auth/verify/code", form.clone()).await.status,
            401
        );
        assert_eq!(
            ana.post("/auth/verify/code", form.clone()).await.status,
            204
        );
        ana.refresh().await;
        assert_eq!(ana.get("/notes").await.status, 200);

        // Again, and the link of the same message
        for (path, form) in [
            ("/auth/verify/code", form),
            ("/auth/verify/resend", json!({})),
        ] {
            let again = ana.post(path, form).await;
            assert_eq!(again.status, 400);
            assert_eq!(again.body["message"], "your email is verified already");
        }
        let link = json!({ "token": token, "password": PASSWORD });
        assert_eq!(nobody.post("/auth/verify", link).await.status, 400);
    }
}

#[actix_web::test]
async fn the_link_works_on_another_device_with_the_password() {
    let (accounts, inbox) = everything(AccountsConfig::default());
    let mut ana = Client::new(&cookies(&accounts));
    ana.register().await;
    let (token, _) = inbox.secrets(1).await;
    let mut phone = Client::new(&ana.auth);
    for (password, status) in [("wrong", 403), (PASSWORD, 204)] {
        let link = json!({ "token": token, "password": password });
        assert_eq!(phone.post("/auth/verify", link).await.status, status);
    }
    assert_eq!(ana.get("/notes").await.status, 200);
}

#[actix_web::test]
async fn verified_email_only_can_be_turned_off() {
    let (accounts, _) = everything(AccountsConfig {
        verified_email_only: false,
        ..Default::default()
    });
    for mode in BOTH {
        let mut client = Client::new(&mode(&accounts));
        if client.register().await.status != 201 {
            client.log_in(PASSWORD).await;
        }
        assert_eq!(client.get("/notes").await.status, 200);
        // Never for this, as the email may belong to someone else.
        let start = client
            .post("/auth/two-factor/start", json!({ "password": PASSWORD }))
            .await;
        assert_eq!(start.code(), (403, "email_not_verified"));
    }
}

/// The strict setting: no login before, and nobody finds out who has an account.
#[actix_web::test]
async fn hides_who_has_an_account_if_a_verified_email_is_required() {
    for mode in BOTH {
        let (accounts, inbox) = everything(AccountsConfig {
            verified_email_required: true,
            ..Default::default()
        });
        let mut ana = Client::new(&mode(&accounts));
        let first = ana.register().await;
        let (_, code) = inbox.secrets(1).await;
        let again = json!({ "username": "eva", "email": EMAIL, "password": PASSWORD });
        let again = ana.post("/auth/register", again).await;
        assert_eq!((first.status, &first.body), (again.status, &again.body));
        assert_eq!(first.body, json!({ "status": "check_your_email" }));
        assert!(ana.is_logged_out());
        assert_eq!(ana.log_in(PASSWORD).await.status, 401);

        for path in ["/auth/verify/resend", "/auth/password/forgot"] {
            for email in ["nobody@example.com", EMAIL] {
                let answer = ana.post(path, json!({ "email": email })).await;
                assert_eq!((answer.status, answer.body), (204, Value::Null));
            }
        }
        let form = json!({ "email": EMAIL, "code": code, "password": PASSWORD });
        assert_eq!(ana.post("/auth/verify/code", form).await.status, 204);
        assert_eq!(ana.log_in(PASSWORD).await.status, 200);
        assert_eq!(ana.get("/notes").await.status, 200);
    }
}

#[actix_web::test]
async fn only_the_email_logs_in_if_the_app_wants_that() {
    let (accounts, _) = everything(AccountsConfig {
        login_with_email_only: true,
        ..Default::default()
    });
    let mut ana = Client::new(&cookies(&accounts));
    ana.register().await;
    let form = json!({ "login": "ana", "password": PASSWORD });
    let answer = ana.post("/auth/login", form).await;
    assert_eq!(answer.body["message"], "log in with your email");
    assert_eq!(ana.log_in(PASSWORD).await.status, 200);
}

#[actix_web::test]
async fn changes_and_logouts() {
    for mode in BOTH {
        let (accounts, inbox) = everything(AccountsConfig::default());
        let mut ana = ana(&mode(&accounts), &inbox).await;
        let mut phone = Client::new(&ana.auth);
        phone.log_in(PASSWORD).await;

        let changed = ana
            .put("/auth/username", json!({ "username": "Eva" }))
            .await;
        assert_eq!(changed.body["username"], "eva");

        // This device stays logged in, the other one does not.
        let form = |current| json!({ "current_password": current, "new_password": NEW });
        assert_eq!(ana.put("/auth/password", form("wrong")).await.status, 403);
        assert_eq!(ana.put("/auth/password", form(PASSWORD)).await.status, 200);
        assert_eq!(ana.get("/auth/me").await.status, 200);
        assert_eq!(phone.get("/auth/me").await.status, 401);
        assert_eq!(phone.log_in(PASSWORD).await.status, 401);

        assert_eq!(phone.log_in(NEW).await.status, 200);
        let mut old = phone.clone();
        assert_eq!(phone.post("/auth/logout", json!({})).await.status, 204);
        assert!(phone.cookies.is_empty());
        assert_eq!(old.get("/auth/me").await.status, 401);
        assert_eq!(ana.get("/auth/me").await.status, 200);

        assert_eq!(phone.log_in(NEW).await.status, 200);
        let everywhere = ana.post("/auth/logout-everywhere", json!({})).await;
        assert_eq!(everywhere.status, 204);
        assert_eq!(phone.get("/auth/me").await.status, 401);
    }
}

#[actix_web::test]
async fn a_forgotten_password() {
    for mode in BOTH {
        let (accounts, inbox) = everything(AccountsConfig::default());
        let mut ana = ana(&mode(&accounts), &inbox).await;
        let mut nobody = Client::new(&ana.auth);
        let forgot = nobody.post("/auth/password/forgot", json!({ "email": EMAIL }));
        assert_eq!(forgot.await.status, 204);
        let token = reset_token(&inbox, 2).await;

        let reset = |new| json!({ "token": token, "new_password": new });
        let short = nobody.post("/auth/password/reset", reset("short")).await;
        assert_eq!(short.code(), (400, "password_too_short"));
        for status in [204, 400] {
            let answer = nobody.post("/auth/password/reset", reset(NEW)).await;
            assert_eq!(answer.status, status);
        }
        assert!(nobody.is_logged_out());
        assert_eq!(ana.get("/auth/me").await.status, 401);
        assert_eq!(nobody.log_in(NEW).await.status, 200);
    }
}

#[actix_web::test]
async fn two_factor_login() {
    for mode in BOTH {
        let (accounts, inbox) = everything(AccountsConfig::default());
        let mut ana = ana(&mode(&accounts), &inbox).await;
        let id = ana.get("/auth/me").await.body["id"].clone();
        let id = id.as_str().unwrap();

        let start = async |ana: &mut Client, form| ana.post("/auth/two-factor/start", form).await;
        assert_eq!(start(&mut ana, json!({})).await.status, 403);
        let started = start(&mut ana, json!({ "password": PASSWORD })).await;
        let url = started.body["url"].as_str().unwrap();
        let secret = started.body["secret"].as_str().unwrap();
        assert!(url.starts_with("otpauth://totp/") && url.contains(secret));
        assert!(secret.len() >= 32);
        let code = json!({ "code": code_of_now(&accounts, id).await });
        let confirmed = ana.post("/auth/two-factor/confirm", code).await;
        let recovery = confirmed.body["recovery_codes"].as_array().unwrap().clone();
        assert_eq!(recovery.len(), 10);
        assert_eq!(ana.get("/auth/me").await.body["two_factor"], true);

        let mut phone = Client::new(&ana.auth);
        let login = phone.log_in(PASSWORD).await;
        assert_eq!(login.body["status"], "code_needed");
        assert!(phone.is_logged_out());
        let token = login.body["token"].clone();
        // The first token is not a login.
        phone.access_token = token.as_str().map(Into::into);
        let name = SessionConfig::default().cookie_name;
        phone.cookies = vec![Cookie::new(name, token.as_str().unwrap().to_string())];
        assert_eq!(phone.get("/auth/me").await.status, 401);
        phone = Client::new(&ana.auth);

        let form = |code: &Value| json!({ "token": token, "code": code });
        let wrong = phone.post("/auth/login/code", form(&json!("wrong"))).await;
        assert_eq!(wrong.status, 403);
        let done = phone.post("/auth/login/code", form(&recovery[0])).await;
        assert_eq!(done.body["status"], "logged_in");
        assert_eq!(phone.get("/notes").await.status, 200);
        let mut thief = Client::new(&ana.auth);
        let again = thief.post("/auth/login/code", form(&recovery[1])).await;
        assert_eq!(again.status, 401);

        for (code, status) in [("wrong", 403), (recovery[2].as_str().unwrap(), 204)] {
            let form = json!({ "password": PASSWORD, "code": code });
            let disabled = ana.post("/auth/two-factor/disable", form).await;
            assert_eq!(disabled.status, status);
        }
        assert_eq!(ana.get("/auth/me").await.body["two_factor"], false);
    }
}

// ---------- Providers ----------

/// What the browser does at the provider, and the way back.
async fn visit_provider(client: &mut Client, url: &str, profile: &str) -> Answer {
    let state = url.split_once("state=").unwrap().1;
    client
        .get(&format!(
            "/auth/providers/google/callback?state={state}&code={profile}"
        ))
        .await
}

#[actix_web::test]
async fn a_website_logs_in_with_a_provider() {
    let (accounts, inbox) = everything(AccountsConfig::default());
    let auth = cookies(&accounts).after_provider("/welcome");
    let mut bob = Client::new(&auth);
    let names = bob.get("/auth/providers").await.body;
    assert_eq!(names, json!(["google", "github"]));

    for expected in ["registered", "logged_in"] {
        bob = Client::new(&auth);
        let start = bob.get("/auth/providers/google/login").await;
        assert_eq!(start.status, 302);
        let back = visit_provider(&mut bob, &start.location, "1:bob@example.com").await;
        assert_eq!(back.location, format!("/welcome#status={expected}"));
        assert_eq!(bob.get("/notes").await.status, 200);
    }

    // Ana has a password, and connects it.
    let mut ana = ana(&auth, &inbox).await;
    let mut other = Client::new(&auth);
    let start = other.get("/auth/providers/google/login").await;
    let taken = visit_provider(&mut other, &start.location, &format!("2:{EMAIL}")).await;
    assert_eq!(taken.location, "/welcome#status=error&code=account_exists");
    assert_eq!(other.get("/notes").await.status, 401);

    let connect = "/auth/providers/google/connect";
    assert_eq!(ana.post(connect, json!({})).await.status, 403);
    let start = ana.post(connect, json!({ "password": PASSWORD })).await;
    let url = start.body["url"].as_str().unwrap();
    let back = visit_provider(&mut ana, url, "2:").await;
    assert_eq!(back.location, "/welcome#status=connected");
    let me = ana.get("/auth/me").await.body;
    assert_eq!(me["providers"], json!(["google"]));

    let disconnect = "/auth/providers/google/disconnect";
    let answer = ana.post(disconnect, json!({ "password": PASSWORD })).await;
    assert_eq!(answer.status, 204);
    let me = ana.get("/auth/me").await.body;
    assert_eq!(me["providers"], json!([]));
}

#[actix_web::test]
async fn an_app_with_tokens_passes_on_what_came_back() {
    let (accounts, inbox) = everything(AccountsConfig::default());
    let auth = tokens(&accounts);
    let mut ana = ana(&auth, &inbox).await;
    let finish = async |client: &mut Client, start: Answer, profile: &str| {
        let url = start.body["url"].as_str().unwrap();
        let state = url.split_once("state=").unwrap().1;
        let answer = json!({ "state": state, "code": profile });
        client.post("/auth/providers/google/callback", answer).await
    };
    let start = ana.post(
        "/auth/providers/google/connect",
        json!({ "password": PASSWORD }),
    );
    let start = start.await;
    let connected = finish(&mut ana, start, "2:").await;
    assert_eq!(connected.body, json!({ "status": "connected" }));

    let mut phone = Client::new(&auth);
    let start = phone.post("/auth/providers/google/login", json!({})).await;
    // Someone who only has the address, without the cookie
    let stolen = Answer {
        body: start.body.clone(),
        ..start
    };
    let mut thief = Client::new(&auth);
    assert_eq!(finish(&mut thief, stolen, "2:").await.status, 400);
    let start = phone.post("/auth/providers/google/login", json!({})).await;
    let done = finish(&mut phone, start, "2:").await;
    assert_eq!(done.body["user"]["username"], "ana");
    assert_eq!(phone.get("/notes").await.status, 200);
}

#[actix_web::test]
async fn a_provider_does_not_skip_the_code() {
    let (accounts, inbox) = everything(AccountsConfig::default());
    let auth = cookies(&accounts);
    let mut ana = ana(&auth, &inbox).await;
    let id = ana.get("/auth/me").await.body["id"].clone();
    let password = json!({ "password": PASSWORD });
    let start = ana
        .post("/auth/providers/google/connect", password.clone())
        .await;
    visit_provider(&mut ana, start.body["url"].as_str().unwrap(), "2:").await;
    ana.post("/auth/two-factor/start", password).await;
    let code = code_of_now(&accounts, id.as_str().unwrap()).await;
    let confirmed = ana
        .post("/auth/two-factor/confirm", json!({ "code": code }))
        .await;

    let mut phone = Client::new(&auth);
    let start = phone.get("/auth/providers/google/login").await;
    let back = visit_provider(&mut phone, &start.location, "2:").await;
    let token = back.location.strip_prefix("/#status=code_needed&token=");
    assert_eq!(phone.get("/auth/me").await.status, 401);
    let form = json!({ "token": token, "code": confirmed.body["recovery_codes"][0] });
    let login = phone.post("/auth/login/code", form).await;
    assert_eq!(login.body["status"], "logged_in");
}

#[actix_web::test]
async fn provider_errors_are_shown_on_the_page() {
    let (accounts, _) = everything(AccountsConfig::default());
    let mut client = Client::new(&cookies(&accounts));
    for (path, code) in [
        ("/auth/providers/unknown/login", "not_found"),
        ("/auth/providers/google/callback", "invalid"),
        ("/auth/providers/google/callback?state=x&code=1:", "invalid"),
    ] {
        let answer = client.get(path).await;
        let expected = format!("/#status=error&code={code}");
        assert_eq!((answer.status, answer.location), (302, expected));
    }
}

#[test]
#[should_panic(expected = "after_provider")]
fn users_only_come_back_to_a_page() {
    let _ = cookies(&accounts()).after_provider("//evil.test");
}

// ---------- What an attacker would try ----------

#[actix_web::test]
async fn other_websites_cannot_use_the_cookies() {
    let (accounts, inbox) = everything(AccountsConfig::default());
    let auth = cookies(&accounts);
    let mut ana = ana(&auth, &inbox).await;
    ana.headers = vec![
        ("Sec-Fetch-Site", "cross-site"),
        ("Origin", "https://evil.test"),
    ];
    for path in [
        "/auth/logout",
        "/auth/login",
        "/auth/register",
        "/auth/verify",
        "/auth/login/code",
        "/auth/password/forgot",
        "/auth/two-factor/start",
        "/auth/providers/google/connect",
        "/notes",
    ] {
        assert_eq!(ana.post(path, json!({})).await.status, 403, "{path}");
    }
    ana.auth = auth.allowed_origins(["https://evil.test"]);
    assert_eq!(ana.post("/notes", json!({})).await.status, 200);
}

#[actix_web::test]
async fn cookies_and_tokens_are_not_mixed_up() {
    let (accounts, inbox) = everything(AccountsConfig::default());
    let (website, api) = (cookies(&accounts), tokens(&accounts));
    let mut browser = ana(&website, &inbox).await;
    let mut phone = Client::new(&api);
    phone.log_in(PASSWORD).await;

    let cookie = browser.cookies[0].value().to_string();
    let mut thief = Client::new(&api);
    thief.cookies = browser.cookies.clone();
    assert_eq!(thief.get("/notes").await.status, 401);
    thief.access_token = Some(cookie);
    assert_eq!(thief.get("/notes").await.status, 401);
    thief.access_token = phone.refresh_token.clone();
    assert_eq!(thief.get("/notes").await.status, 401);

    let mut thief = Client::new(&website);
    let name = SessionConfig::default().cookie_name;
    for token in [&phone.access_token, &phone.refresh_token] {
        thief.cookies = vec![Cookie::new(name.clone(), token.clone().unwrap())];
        thief.access_token = token.clone();
        assert_eq!(thief.get("/notes").await.status, 401);
    }
    // There is nothing to refresh with cookies.
    assert_eq!(browser.post("/auth/refresh", json!({})).await.status, 404);
}

#[actix_web::test]
async fn nobody_chooses_their_role_or_gets_more_than_it_allows() {
    for mode in BOTH {
        let (accounts, inbox) = everything(AccountsConfig::default());
        let mut ana = ana(&mode(&accounts), &inbox).await;
        assert_eq!(ana.get("/users").await.code(), (403, "forbidden"));
        let mut eve = Client::new(&ana.auth);
        let form = json!({
            "username": "eve", "email": "eve@example.com", "password": PASSWORD,
            "role": "super_admin", "email_verified_at": 0,
        });
        let registered = eve.post("/auth/register", form).await;
        assert_eq!(registered.body["user"]["role"], "user");
        assert_eq!(registered.body["user"]["email_verified"], false);

        let id = ana.get("/auth/me").await.body["id"].clone();
        let system = accounts.as_system();
        system
            .change_role(id.as_str().unwrap(), Role::ADMIN)
            .await
            .unwrap();
        ana.refresh().await;
        assert_eq!(ana.get("/users").await.status, 200);
    }
}

#[actix_web::test]
async fn requests_are_counted_by_the_right_address() {
    let config = || AccountsConfig {
        request_limits: RequestLimits {
            per_ip: 2,
            ..Default::default()
        },
        ..Default::default()
    };
    let forgot = async |client: &mut Client| {
        let form = json!({ "email": "x@example.com" });
        client.post("/auth/password/forgot", form).await.status
    };
    let (one, two) = (
        ("X-Forwarded-For", "1.1.1.1"),
        ("X-Forwarded-For", "2.2.2.2"),
    );

    // Without a proxy, the header is a lie.
    let mut client = Client::new(&cookies(&everything(config()).0));
    for (header, status) in [(one, 204), (two, 204), (one, 429), (two, 429)] {
        client.headers = vec![header];
        assert_eq!(forgot(&mut client).await, status);
    }
    let mut client = Client::new(&cookies(&everything(config()).0).behind_proxy());
    for (header, status) in [(one, 204), (one, 204), (one, 429), (two, 204)] {
        client.headers = vec![header];
        assert_eq!(forgot(&mut client).await, status);
    }
    // Two proxies: the last address is the same for everyone.
    let (one, two) = (
        ("X-Forwarded-For", "1.1.1.1, 9.9.9.9"),
        ("X-Forwarded-For", "2.2.2.2, 9.9.9.9"),
    );
    let mut client = Client::new(&cookies(&everything(config()).0).behind_proxies(2));
    for (header, status) in [(one, 204), (one, 204), (one, 429), (two, 204)] {
        client.headers = vec![header];
        assert_eq!(forgot(&mut client).await, status);
    }
}

#[actix_web::test]
async fn bad_requests_get_a_json_answer() {
    let mut client = Client::new(&cookies(&accounts()));
    let answer = client.post("/auth/login", json!({ "login": "ana" })).await;
    assert_eq!(answer.code(), (400, "invalid"));
    let message = answer.body["message"].as_str().unwrap();
    assert!(message.contains("missing field `password`"), "{message}");
    assert_eq!(client.get("/auth/login").await.status, 405);
}
