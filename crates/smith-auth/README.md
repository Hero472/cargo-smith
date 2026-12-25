# smith-auth

User accounts, JWT or cookie-session login, roles and permissions for
[Actix Web](https://actix.rs). Works with any database.

```rust,no_run
use actix_web::{App, HttpServer, web};
use smith_auth::{AuthError, AuthService, CurrentUser, JwtMiddleware, Permission, Role};

const EDIT_POSTS: Permission = Permission::new("edit_posts");
/// Give it to users, and register it with `Accounts::with_roles`.
pub const EDITOR: Role = Role::new("editor").can(&[EDIT_POSTS]);

async fn edit_post(user: CurrentUser) -> Result<String, AuthError> {
    user.require(EDIT_POSTS)?; // or answer 403
    Ok(format!("edited by {}", user.id))
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    // Reads JWT_SECRET, which must be at least 32 bytes long.
    let auth = AuthService::from_env().map_err(std::io::Error::other)?;

    HttpServer::new(move || {
        App::new().service(
            web::scope("/posts")
                .wrap(JwtMiddleware::new(auth.clone()))
                .route("", web::put().to(edit_post)),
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
    let user = accounts.login("ana", "correct horse", None).await?.into_user()?;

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
  `with_token_data`, and read it with `user.read_data()`.
- **Sessions:** a random cookie of which only the hash is stored. Wrap the app in
  `CrossOriginProtection` too, so other websites cannot use the cookie.
- **Roles:** super admin, admin and user, plus your own with the permissions you choose. Check them
  with `user.require(...)`, or for a whole section with `RequirePermission`. They work the same for
  tokens and sessions.
- **Acting on others:** `accounts.acting_as(&user)` blocks, deletes, creates or promotes users, within
  the limits of who asks. Nobody can promote themselves, and the last super admin stays. For what the
  app does by itself, `accounts.as_system()` checks nothing.
- **Teams:** a role in each team that only counts there, after `with_teams`. Ask with
  `accounts.teams().member(&team_id, &user)`, and then `member.require(...)`. Administrators manage
  teams without seeing their data.
- **Sensitive actions:** `accounts.require_now(&user, ...)` asks the database instead of the token.
- **Failed logins** are limited per account and IP address, in the memory of each process. Pass the
  address to `login`, or strangers can lock users out.
- **Email verification** with a link or a code, and **password reset** with a link, after `with_email`. With `verified_email_required`,
  strangers cannot find out whether an email has an account.
- **Google, GitHub and Discord**, or your own provider, with the feature `oauth` and `with_providers`.
  Users recognized by their ID, never joined with an account because of an equal email. For a database,
  implement `IdentityStore`.
- **Two-factor login** with codes from an app such as Google Authenticator, and recovery codes, after
  `with_two_factor`. Users turn it on themselves. `login` then returns `Login::CodeNeeded` for them,
  and `finish_login` takes the code. For a database, implement `TwoFactorStore`.
- **Encryption:** `encrypt` and `decrypt` (AES-256-GCM), after `with_encryption_key`.

Logging out stops a refresh token at once, but an access token works until it expires.
