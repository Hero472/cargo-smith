//! Log in with GitHub or Google. Everything is kept in memory.
//!
//! Create an OAuth app at <https://github.com/settings/developers> with the return
//! address `http://localhost:8080/auth/github/callback`, or a client ID at
//! <https://console.cloud.google.com/apis/credentials> with
//! `http://localhost:8080/auth/google/callback`. Then run, for example:
//!
//! ```text
//! GITHUB_ID=... GITHUB_SECRET=... cargo run -p smith-auth --features oauth --example social_login
//! ```
//!
//! And open <http://localhost:8080>.

use std::env::var;

use actix_web::{App, HttpRequest, HttpResponse, HttpServer, Responder, web};
use smith_auth::{
    Accounts, AuthError, CrossOriginProtection, CurrentUser, GitHub, Google, MemoryIdentities,
    MemorySessions, MemoryUsers, Provider, ProviderAnswer, SessionConfig, SessionMiddleware,
    client_ip,
};

const URL: &str = "http://localhost:8080";

/// `/auth/{provider}`: sends the user to the provider.
async fn start(
    name: web::Path<String>,
    accounts: web::Data<Accounts>,
    req: HttpRequest,
) -> Result<impl Responder, AuthError> {
    let provider = accounts.find_provider(&name)?;
    let start = accounts
        .start_provider_login(provider, client_ip(&req, false))
        .await?;
    Ok(HttpResponse::Found()
        .insert_header(("Location", start.url))
        .cookie(start.cookie)
        .finish())
}

/// `/auth/{provider}/callback`: the provider sends the user back here.
async fn callback(
    name: web::Path<String>,
    answer: web::Query<ProviderAnswer>,
    accounts: web::Data<Accounts>,
    sessions: web::Data<SessionConfig>,
    req: HttpRequest,
) -> Result<impl Responder, AuthError> {
    let provider = accounts.find_provider(&name)?;
    let login = accounts
        .finish_provider_login(provider, &answer, &req)
        .await?;
    // This example has no two-factor login. See the example `two_factor`.
    let user = login.login.into_user()?;
    let session = accounts.start_session(&user, sessions.ttl).await?;
    // Always to a page of your own, and never to an address from the request.
    Ok(HttpResponse::Found()
        .insert_header(("Location", "/me"))
        .cookie(sessions.cookie(session))
        .finish())
}

async fn me(user: CurrentUser, accounts: web::Data<Accounts>) -> Result<impl Responder, AuthError> {
    let email = accounts.find_user_by_id(&user.id).await?;
    let email = email.and_then(|user| user.email).unwrap_or_default();
    let providers = accounts.connected_providers(&user.id).await?;
    Ok(format!(
        "{email}, with {providers:?}. Your ID is {}",
        user.id
    ))
}

async fn home(names: web::Data<Vec<&'static str>>) -> impl Responder {
    let links = names
        .iter()
        .map(|name| format!("<p><a href='/auth/{name}'>Log in with {name}</a></p>"));
    HttpResponse::Ok()
        .content_type("text/html")
        .body(links.collect::<String>())
}

#[actix_web::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut providers: Vec<Box<dyn Provider>> = Vec::new();
    if let (Ok(id), Ok(secret)) = (var("GITHUB_ID"), var("GITHUB_SECRET")) {
        let return_url = format!("{URL}/auth/github/callback");
        providers.push(Box::new(GitHub::new(&id, &secret, &return_url)?));
    }
    if let (Ok(id), Ok(secret)) = (var("GOOGLE_ID"), var("GOOGLE_SECRET")) {
        let return_url = format!("{URL}/auth/google/callback");
        providers.push(Box::new(Google::new(&id, &secret, &return_url)?));
    }
    if providers.is_empty() {
        return Err("set GITHUB_ID and GITHUB_SECRET, or GOOGLE_ID and GOOGLE_SECRET".into());
    }
    let names: Vec<_> = providers.iter().map(|p| p.kind().as_str()).collect();
    let accounts = Accounts::builder(MemoryUsers::default(), MemorySessions::default())
        .with_providers(MemoryIdentities::default(), providers)
        .build()?;
    // Without HTTPS, only for this example on your computer.
    let sessions = SessionConfig {
        secure: false,
        ..Default::default()
    };

    println!("Open {URL}");
    let server = HttpServer::new(move || {
        App::new()
            .wrap(CrossOriginProtection::default())
            .app_data(web::Data::new(accounts.clone()))
            .app_data(web::Data::new(sessions.clone()))
            .app_data(web::Data::new(names.clone()))
            .route("/", web::get().to(home))
            .route("/auth/{provider}", web::get().to(start))
            .route("/auth/{provider}/callback", web::get().to(callback))
            .service(
                web::resource("/me")
                    .wrap(SessionMiddleware::new(accounts.clone(), sessions.clone()))
                    .route(web::get().to(me)),
            )
    });
    Ok(server.bind(("127.0.0.1", 8080))?.run().await?)
}
