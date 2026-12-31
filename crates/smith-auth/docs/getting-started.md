# Getting started

An API where people register, log in and see their own page. It keeps everything in memory, so there is
nothing to install.

```bash
cargo new my-app && cd my-app
cargo add actix-web smith-auth
```

Put this in `src/main.rs`:

```rust,no_run
use actix_web::{App, HttpServer, web};
use smith_auth::{
    Accounts, AuthRoutes, AuthService, CurrentUser, MemorySessions, MemoryUsers, generate_secret,
};

/// Taking a `CurrentUser` tells you who is asking.
async fn my_notes(user: CurrentUser) -> String {
    format!("the notes of {}", user.username.unwrap_or(user.id))
}

#[actix_web::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Signs the tokens. A real app uses `AuthService::from_env()`, so that it stays the same.
    let tokens = AuthService::new(generate_secret())?;
    let accounts = Accounts::builder(MemoryUsers::default(), MemorySessions::default()).build()?;
    let auth = AuthRoutes::tokens(accounts, tokens);

    let server = HttpServer::new(move || {
        App::new()
            // Ready-made: register, log in, log out, change the password...
            .service(web::scope("/auth").configure(auth.routes()))
            // Yours, only for users who are logged in
            .service(
                web::scope("/notes")
                    .wrap(auth.login_required())
                    .route("", web::get().to(my_notes)),
            )
    });
    server.bind(("127.0.0.1", 8080))?.run().await?;
    Ok(())
}
```

Start it with `cargo run`, and try it in another terminal:

```bash
curl -X POST localhost:8080/auth/register -H "Content-Type: application/json" \
  -d '{"username": "ana", "email": "ana@example.com", "password": "correct horse"}'

curl -X POST localhost:8080/auth/login -H "Content-Type: application/json" \
  -d '{"login": "ana", "password": "correct horse"}'
# {"status":"logged_in","user":{"username":"ana",...},"access_token":"eyJ...","refresh_token":"eyJ..."}

curl localhost:8080/notes -H "Authorization: Bearer eyJ..."
# the notes of ana
```

Without the token, `/notes` answers 401.

## The three things to remember

1. **`Accounts`** has the users and the rules. Here you turn on emails, two-factor login and so on.
2. **`AuthRoutes`** puts it in your app: `routes()` for logins, and `login_required()` around your own routes. For a
   website, use `AuthRoutes::cookies` instead of `tokens`.
3. **`CurrentUser`** is who made the request. Take it as a parameter of your handler.

Next, see [all the routes](routes.md), [make it yours](personalization.md), read [how it works](how-it-works.md), or pick a topic in the
[list of guides](../README.md#guides).
