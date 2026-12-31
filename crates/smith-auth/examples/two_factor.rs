//! Log in with a password and a code from your phone. Everything is kept in memory.
//!
//! ```text
//! cargo run -p smith-auth --example two_factor
//! ```
//!
//! Open <http://localhost:8080>, and log in as `ana` with `correct horse`.

use actix_web::cookie::{Cookie, SameSite, time};
use actix_web::{App, HttpRequest, HttpResponse, HttpServer, web};
use qrcode::QrCode;
use qrcode::render::svg;
use serde::Deserialize;
use smith_auth::{
    Accounts, AuthError, CrossOriginProtection, CurrentUser, Login, MemorySessions,
    MemoryTwoFactor, MemoryUsers, Registration, SessionConfig, SessionMiddleware, UserRecord,
    client_ip, generate_secret,
};

type Answer = Result<HttpResponse, AuthError>;

#[derive(Deserialize)]
struct Form {
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    code: String,
}

const LOGIN: &str = "<form method=post action=/login><input name=username placeholder=ana>
    <input name=password type=password placeholder='correct horse'><button>Log in</button></form>";
const CODE: &str = "<form method=post action=/login/code><input name=code autofocus
    autocomplete=one-time-code placeholder='code, or recovery code'><button>Log in</button></form>";
const TURN_ON: &str = "<form method=post action=/me/two-factor><input name=password type=password
    placeholder=password><button>Protect my account</button></form>";
const CONFIRM: &str = "<form method=post action=/me/two-factor/confirm><input name=code
    placeholder='code'><button>Turn on</button></form>";
const TURN_OFF: &str = "<form method=post action=/me/two-factor/off><input name=password
    type=password placeholder=password><input name=code placeholder='code, or recovery code'>
    <button>Turn off</button></form>";

fn page(body: &str) -> HttpResponse {
    HttpResponse::Ok()
        .content_type("text/html; charset=utf-8")
        // It may show a secret.
        .insert_header(("Cache-Control", "no-store"))
        .body(format!(
            "<!doctype html><title>Two-factor login</title>{body}"
        ))
}

// ---------- Logging in ----------

async fn login(
    form: web::Form<Form>,
    accounts: web::Data<Accounts>,
    sessions: web::Data<SessionConfig>,
    req: HttpRequest,
) -> Answer {
    let ip = client_ip(&req, false);
    match accounts.login(&form.username, &form.password, ip).await? {
        Login::Done(user) => log_in(&accounts, &sessions, &user).await,
        // Kept in a cookie until the code arrives. An API can answer with it instead.
        Login::CodeNeeded(token) => {
            let mut answer = page(CODE);
            let cookie = Cookie::build("login", token)
                .path("/login")
                .http_only(true)
                .same_site(SameSite::Strict)
                .max_age(time::Duration::minutes(5));
            answer
                .add_cookie(&cookie.finish())
                .map_err(|e| AuthError::Internal(e.to_string()))?;
            Ok(answer)
        }
    }
}

async fn code(
    form: web::Form<Form>,
    accounts: web::Data<Accounts>,
    sessions: web::Data<SessionConfig>,
    req: HttpRequest,
) -> Answer {
    let token = req.cookie("login").map(|c| c.value().to_string());
    let token = token.unwrap_or_default();
    let ip = client_ip(&req, false);
    match accounts.finish_login(&token, &form.code, ip).await {
        Ok(user) => log_in(&accounts, &sessions, &user).await,
        // Try again with the same token.
        Err(AuthError::Forbidden(text)) => Ok(page(&format!("<p>{text}</p>{CODE}"))),
        Err(other) => Err(other),
    }
}

async fn log_in(accounts: &Accounts, sessions: &SessionConfig, user: &UserRecord) -> Answer {
    let session = accounts.start_session(user, sessions.ttl).await?;
    Ok(HttpResponse::SeeOther()
        .insert_header(("Location", "/me"))
        .cookie(sessions.cookie(session))
        .finish())
}

// ---------- Turning it on and off ----------

async fn me(user: CurrentUser, accounts: web::Data<Accounts>) -> Answer {
    let on = accounts.has_two_factor(&user.id).await?;
    let form = if on { TURN_OFF } else { TURN_ON };
    Ok(page(&format!(
        "<p>You are in. Codes needed: {on}</p>{form}"
    )))
}

async fn start(user: CurrentUser, form: web::Form<Form>, accounts: web::Data<Accounts>) -> Answer {
    let url = accounts
        .start_two_factor(&user, Some(&form.password))
        .await?;
    // Drawn here. Never send this address to a QR code website.
    let qr = QrCode::new(&url).map_err(|e| AuthError::Internal(e.to_string()))?;
    let image = qr.render::<svg::Color>().min_dimensions(240, 240).build();
    let secret = url.split(['=', '&']).nth(1).unwrap_or_default();
    Ok(page(&format!(
        "<p>Scan it with your app, or type in {secret}</p>{image}{CONFIRM}"
    )))
}

async fn confirm(
    user: CurrentUser,
    form: web::Form<Form>,
    accounts: web::Data<Accounts>,
) -> Answer {
    let codes = accounts.confirm_two_factor(&user, &form.code).await?;
    Ok(page(&format!(
        "<p>It is on. Save these codes for when you lose your phone. Each works once, and you
         will not see them again:</p><pre>{}</pre><a href=/me>Done</a>",
        codes.join("\n")
    )))
}

async fn off(user: CurrentUser, form: web::Form<Form>, accounts: web::Data<Accounts>) -> Answer {
    accounts
        .disable_two_factor(&user, Some(&form.password), &form.code)
        .await?;
    Ok(HttpResponse::SeeOther()
        .insert_header(("Location", "/me"))
        .finish())
}

#[actix_web::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // In your app, read the key from the environment. It must stay the same.
    let accounts = Accounts::builder(MemoryUsers::default(), MemorySessions::default())
        .with_two_factor(MemoryTwoFactor::default(), "Smith Auth", &generate_secret())
        .build()?;
    let ana = Registration {
        username: Some("ana".into()),
        email: Some("ana@example.com".into()),
        password: "correct horse".into(),
        ..Default::default()
    };
    accounts.register(ana, None).await?;
    // Without HTTPS, only for this example on your computer.
    let sessions = SessionConfig {
        secure: false,
        ..Default::default()
    };

    println!("Open http://localhost:8080 and log in as ana, with: correct horse");
    let server = HttpServer::new(move || {
        App::new()
            .wrap(CrossOriginProtection::default())
            .app_data(web::Data::new(accounts.clone()))
            .app_data(web::Data::new(sessions.clone()))
            .route("/", web::get().to(async || page(LOGIN)))
            .route("/login", web::post().to(login))
            .route("/login/code", web::post().to(code))
            .service(
                web::scope("/me")
                    .wrap(SessionMiddleware::new(accounts.clone(), sessions.clone()))
                    .route("", web::get().to(me))
                    .route("/two-factor", web::post().to(start))
                    .route("/two-factor/confirm", web::post().to(confirm))
                    .route("/two-factor/off", web::post().to(off)),
            )
    });
    Ok(server.bind(("127.0.0.1", 8080))?.run().await?)
}
