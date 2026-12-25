# Getting started

An API where people register, log in and see their own page. It keeps everything in memory, so there is
nothing to install.

```bash
cargo new my-app && cd my-app
cargo add actix-web smith-auth
cargo add serde --features derive
```

Put this in `src/main.rs`:

```rust,no_run
use actix_web::{App, HttpRequest, HttpResponse, HttpServer, web};
use serde::Deserialize;
use smith_auth::{
    Accounts, AuthError, AuthService, CurrentUser, JwtMiddleware, MemorySessions, MemoryUsers,
    Registration, client_ip, generate_secret,
};

#[derive(Deserialize)]
struct LoginForm {
    name: String,
    password: String,
}

async fn register(
    accounts: web::Data<Accounts>,
    body: web::Json<Registration>,
    req: HttpRequest,
) -> Result<HttpResponse, AuthError> {
    accounts
        .register(body.into_inner(), client_ip(&req, false))
        .await?;
    Ok(HttpResponse::Created().finish())
}

async fn login(
    accounts: web::Data<Accounts>,
    auth: web::Data<AuthService>,
    body: web::Json<LoginForm>,
    req: HttpRequest,
) -> Result<HttpResponse, AuthError> {
    let login = accounts
        .login(&body.name, &body.password, client_ip(&req, false))
        .await?;
    let tokens = accounts.issue_tokens(&auth, &login.into_user()?).await?;
    Ok(HttpResponse::Ok().json(tokens))
}

/// Taking a `CurrentUser` is what makes a login necessary.
async fn me(user: CurrentUser) -> HttpResponse {
    HttpResponse::Ok().json(user)
}

async fn logout(
    accounts: web::Data<Accounts>,
    user: CurrentUser,
) -> Result<HttpResponse, AuthError> {
    accounts.logout(&user).await?;
    Ok(HttpResponse::NoContent().finish())
}

#[actix_web::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Signs the tokens. A real app uses `AuthService::from_env()`, so that it stays the same.
    let auth = AuthService::new(generate_secret())?;
    let accounts = Accounts::new(MemoryUsers::default(), MemorySessions::default());

    let server = HttpServer::new(move || {
        App::new()
            .app_data(web::Data::new(accounts.clone()))
            .app_data(web::Data::new(auth.clone()))
            .route("/register", web::post().to(register))
            .route("/login", web::post().to(login))
            .service(
                web::scope("/account")
                    .wrap(JwtMiddleware::new(auth.clone()))
                    .route("/me", web::get().to(me))
                    .route("/logout", web::post().to(logout)),
            )
    });
    server.bind(("127.0.0.1", 8080))?.run().await?;
    Ok(())
}
```

Start it with `cargo run`, and try it in another terminal:

```bash
curl -X POST localhost:8080/register -H "Content-Type: application/json" \
  -d '{"username": "ana", "email": "ana@example.com", "password": "correct horse"}'

curl -X POST localhost:8080/login -H "Content-Type: application/json" \
  -d '{"name": "ana", "password": "correct horse"}'
# {"access_token":"eyJ...","refresh_token":"eyJ..."}

curl localhost:8080/account/me -H "Authorization: Bearer eyJ..."
# {"id":"...","username":"ana","role":"user","permissions":[]}
```

Without the token, `/account/me` answers 401.

## The three things to remember

1. **`Accounts`** does everything with users: register, log in, log out, change a password.
2. **A middleware** protects a group of routes: `JwtMiddleware` here, or `SessionMiddleware` for cookies.
3. **`CurrentUser`** is who made the request. Take it as a parameter of your handler.

Next, read [how it works](how-it-works.md), or pick a topic in the [list of guides](../README.md#guides).
