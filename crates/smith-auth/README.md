# smith-auth

User accounts, JWT or cookie-session login, and typed role guards for
[Actix Web](https://actix.rs). Works with any database.

```rust,no_run
use actix_web::{App, HttpServer, web};
use smith_auth::{Admin, AnyOf, AuthGuard, AuthService, JwtMiddleware, User};

type RequireStaff = AuthGuard<AnyOf<(Admin, User)>>;

async fn dashboard(guard: RequireStaff) -> String {
    format!("hello {}", guard.id)
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    // Reads JWT_SECRET, which must be at least 32 bytes long.
    let auth = AuthService::from_env().map_err(std::io::Error::other)?;

    HttpServer::new(move || {
        App::new().service(
            web::scope("/staff")
                .wrap(JwtMiddleware::new(auth.clone()))
                .route("", web::get().to(dashboard)),
        )
    })
    .bind(("127.0.0.1", 8080))?
    .run()
    .await
}
```

## Accounts

`Accounts` handles registration, login, password changes and logout. Give it a `UserStore` and a
`SessionStore`: implement those two traits for your database, or take the MongoDB ones from
[`cargo-smith`](https://crates.io/crates/cargo-smith). This example keeps everything in memory.

```rust,no_run
use smith_auth::{
    Accounts, AuthService, MemorySessions, MemoryUsers, Registration, SessionConfig,
};

async fn example(auth: AuthService) -> Result<(), smith_auth::AuthError> {
    let accounts = Accounts::new(MemoryUsers::default(), MemorySessions::default());
    let registration = Registration {
        username: Some("ana".into()),
        email: Some("ana@example.com".into()),
        password: "correct horse".into(),
    };
    accounts.register(registration, None).await?;
    let user = accounts.login("ana", "correct horse", None).await?;

    // Either tokens, checked by `JwtMiddleware`...
    let tokens = accounts.issue_tokens(&auth, &user).await?;
    let tokens = accounts.refresh_tokens(&auth, &tokens.refresh_token).await?;

    // ...or a cookie, checked by `SessionMiddleware`.
    let config = SessionConfig::default();
    let cookie = config.cookie(accounts.start_session(&user, config.ttl).await?);

    accounts.logout_everywhere(&user.id).await
}
```

- **Usernames** are optional with `username_required: false`, for users who log in with their email.
- **Tokens:** 15 minutes of access, renewed with single-use refresh tokens. Using one twice ends
  that login.
- **Your own data in tokens**, such as the company of a user: implement `TokenData`, set it with
  `with_token_data`, and read it with `guard.read_data()`.
- **Sessions:** a random cookie of which only the hash is stored. Wrap the app in
  `CrossOriginProtection` too, so other websites cannot use the cookie.
- **Guards:** `RequireAuth`, `RequireAnyRole`, `RequireAdmin`, `RequireUser`, `RequireGuest`, or
  your own roles with `define_custom_roles!`. They work the same for tokens and sessions.
- **Failed logins** are limited per account and IP address, in the memory of each process. Pass the
  address to `login`, or strangers can lock users out.
- **Email verification** with a link or a code, and **password reset** with a link, after `with_email`. With `verified_email_required`,
  strangers cannot find out whether an email has an account.
- **Encryption:** `encrypt` and `decrypt` (AES-256-GCM), after `with_encryption_key`.

Logging out stops a refresh token at once, but an access token works until it expires.
