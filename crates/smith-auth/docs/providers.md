# Google, GitHub and Discord

Users click "Log in with Google", and need no password in your app.

## Set up

1. Turn on the feature: `cargo add smith-auth --features oauth`.
2. Create a client ID and secret at [Google](https://console.cloud.google.com/apis/credentials),
   [GitHub](https://github.com/settings/developers) or
   [Discord](https://discord.com/developers/applications). They ask for the **return address**: the route of
   your app where users come back. It has to match exactly.
3. Add them:

```rust
use smith_auth::{AccountsBuilder, AuthError, GitHub, Google, MemoryIdentities};

fn set_up(accounts: AccountsBuilder, google: &str, github: &str) -> Result<AccountsBuilder, AuthError> {
    let google = Google::new("id", google, "https://example.com/auth/google/callback")?;
    let github = GitHub::new("id", github, "https://example.com/auth/github/callback")?;
    Ok(accounts.with_providers(
        MemoryIdentities::default(),
        vec![Box::new(google), Box::new(github)],
    ))
}
```

`MemoryIdentities` forgets everything when the app stops. In production, pass a [store for your database](databases.md).

## Two routes, for all of them

```rust
use actix_web::{HttpRequest, HttpResponse, web};
use smith_auth::{Accounts, AuthError, ProviderAnswer, SessionConfig, client_ip};

/// `GET /auth/{provider}`: sends the user to Google.
async fn start(
    accounts: web::Data<Accounts>,
    name: web::Path<String>,
    req: HttpRequest,
) -> Result<HttpResponse, AuthError> {
    let provider = accounts.find_provider(&name)?;
    let start = accounts
        .start_provider_login(provider, client_ip(&req, false))
        .await?;
    Ok(HttpResponse::Found()
        .insert_header(("Location", start.url))
        .cookie(start.cookie)
        .finish())
}

/// `GET /auth/{provider}/callback`: Google sends them back here.
async fn callback(
    accounts: web::Data<Accounts>,
    sessions: web::Data<SessionConfig>,
    name: web::Path<String>,
    answer: web::Query<ProviderAnswer>,
    req: HttpRequest,
) -> Result<HttpResponse, AuthError> {
    let provider = accounts.find_provider(&name)?;
    let done = accounts
        .finish_provider_login(provider, &answer, &req)
        .await?;
    // With two-factor login, match on `done.login` instead.
    let user = done.login.into_user()?;
    let token = accounts.start_session(&user, sessions.ttl).await?;
    Ok(HttpResponse::Found()
        .insert_header(("Location", "/"))
        .cookie(sessions.cookie(token))
        .finish())
}
```

Try it with [`examples/social_login.rs`](../examples/social_login.rs), a complete app.

## Good to know

- **New users have no password and no username.** `done.outcome` is `Registered` for them, so you can ask for a
  username and save it with `change_username`.
- **An account with the same email is never joined automatically.** The answer is 409: log in, and connect
  Google. Otherwise, whoever registered with your email first could share your account.
  The only exception is an account that nobody can log in to, because its registration with a provider stopped
  halfway. The next login with the same verified email finishes it, after 5 minutes.
- Users are recognized by their ID at Google, so they can change their email there.
- Each login works once, for 10 minutes, and only in the browser that started it.
- Users who want a password too can create one with a [password reset](accounts.md#forgotten-passwords).

**With JWTs**, never put your tokens in the address of a redirect. Register a page of your frontend as the return
address instead. It posts the `code` and `state` to your API with `credentials: "include"`, and gets the tokens as
the answer. The frontend and the API must share a domain.

## Connecting to an account

For users who are logged in and want Google as a second way in:

```rust
use smith_auth::{Accounts, AuthError, CurrentUser, ProviderKind};

async fn connect(
    accounts: &Accounts,
    user: &CurrentUser,
    password: Option<&str>,
) -> Result<(), AuthError> {
    // Redirect to `start.url` with `start.cookie`, as above. The same callback finishes it.
    let start = accounts
        .start_connecting(ProviderKind::Google, user, password)
        .await?;
    assert!(start.url.starts_with("https://"));

    let connected = accounts.connected_providers(&user.id).await?; // for a settings page
    assert!(connected.len() < 10);
    accounts
        .disconnect_provider(ProviderKind::Google, user, password)
        .await?;
    Ok(())
}
```

- Both ask for the password again. Users without one must have logged in within the last 10 minutes.
- Nobody can disconnect their only way to log in.
- Resetting the password disconnects all providers, in case one belongs to a thief. Changing it does not.

## Another provider

Implement `Provider` with the help of `OAuthClient`. Its documentation has GitLab as a complete example. `state`,
PKCE and the rest of the security are done for you.
