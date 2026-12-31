# Tokens and sessions

After [`login`](accounts.md) you choose how the client stays logged in. **A website: cookie session. A mobile
app or an API: JWT.** [How it works](how-it-works.md#what-a-login-is) compares them.

## JWT

[Getting started](getting-started.md) has the login. Clients also need a route to refresh:

```rust
use actix_web::{HttpResponse, web};
use serde::Deserialize;
use smith_auth::{Accounts, AuthError, AuthService};

#[derive(Deserialize)]
struct Refresh {
    refresh_token: String,
}

/// Public: the access token has expired by then.
async fn refresh(
    accounts: web::Data<Accounts>,
    auth: web::Data<AuthService>,
    body: web::Json<Refresh>,
) -> Result<HttpResponse, AuthError> {
    let tokens = accounts.refresh_tokens(&auth, &body.refresh_token).await?;
    Ok(HttpResponse::Ok().json(tokens))
}
```

What the client does:

1. Send the access token as `Authorization: Bearer <token>`. WebSockets may use `?token=` instead.
2. On a 401, post the refresh token and **save both new tokens**. Each refresh token works once.
3. If the answer got lost, try again with the same token within 30 seconds. Later, the login ends, because
   someone may have stolen the token.

`AuthService::from_env()` reads:

| Variable | |
|---|---|
| `JWT_SECRET` | Required, at least 32 bytes. Create one with `openssl rand -hex 32`. Changing it logs everyone out |
| `JWT_ISSUER`, `JWT_AUDIENCE` | Optional. Who creates the tokens, and for which app. Tokens with other values are refused, so one app's tokens do not work in another |
| `ENCRYPTION_KEY` | Optional, for `auth.encrypt` and `auth.decrypt` |

Wrap only the routes that need a login in `JwtMiddleware`, or nobody can reach `/login`.

## Cookie sessions

```rust
use actix_web::{App, HttpRequest, HttpResponse, web};
use serde::Deserialize;
use smith_auth::{
    Accounts, AuthError, CrossOriginProtection, CurrentUser, SessionConfig, SessionMiddleware,
    client_ip,
};

#[derive(Deserialize)]
struct LoginForm {
    name: String,
    password: String,
}

async fn login(
    accounts: web::Data<Accounts>,
    sessions: web::Data<SessionConfig>,
    body: web::Json<LoginForm>,
    req: HttpRequest,
) -> Result<HttpResponse, AuthError> {
    let ip = client_ip(&req, false);
    let login = accounts.login(&body.name, &body.password, ip).await?;
    let token = accounts
        .start_session(&login.into_user()?, sessions.ttl)
        .await?;
    Ok(HttpResponse::Ok().cookie(sessions.cookie(token)).finish())
}

async fn logout(
    accounts: web::Data<Accounts>,
    sessions: web::Data<SessionConfig>,
    user: CurrentUser,
) -> Result<HttpResponse, AuthError> {
    accounts.logout(&user).await?;
    Ok(HttpResponse::NoContent()
        .cookie(sessions.removal_cookie())
        .finish())
}

fn app(accounts: Accounts) {
    let sessions = SessionConfig {
        secure: true, // `false` only on your own computer, without HTTPS
        ..Default::default()
    };
    let app = App::new()
        .wrap(CrossOriginProtection::new(["https://app.example.com"]))
        .app_data(web::Data::new(accounts.clone()))
        .app_data(web::Data::new(sessions.clone()))
        .route("/login", web::post().to(login))
        .service(
            web::scope("/account")
                .wrap(SessionMiddleware::new(accounts, sessions))
                .route("/logout", web::post().to(logout)),
        );
}
```

- **Wrap the whole app in `CrossOriginProtection`.** Browsers send cookies with requests made by other websites
  too, and it refuses those. List the other sites that may use your API, or use `default()` for none.
- It does not check `GET` requests, so they must never change anything.
- A frontend on another address has to send the cookie: `fetch(url, { credentials: "include" })`. It must share
  the domain, such as `app.example.com` and `api.example.com`.
- JavaScript cannot read the cookie.

## Your own data in the token

If most requests need the same small thing, such as the user's company, put it in the token and save a trip to
the database:

```rust
use serde::{Deserialize, Serialize};
use smith_auth::{AccountsBuilder, AuthError, CurrentUser, TokenData, UserRecord, async_trait};

#[derive(Serialize, Deserialize)]
struct MyData {
    company_id: String,
}

struct Companies; // with your database inside

#[async_trait]
impl TokenData for Companies {
    type Data = MyData;

    async fn load(&self, user: &UserRecord) -> Result<MyData, AuthError> {
        // Look up the company of `user.id` here.
        Ok(MyData { company_id: format!("company of {}", user.id) })
    }
}

fn set_up(accounts: AccountsBuilder) -> AccountsBuilder {
    accounts.with_token_data(Companies)
}

async fn invoices(user: CurrentUser) -> Result<String, AuthError> {
    let my: MyData = user.read_data()?;
    Ok(format!("invoices of {}", my.company_id))
}
```

- `load` runs at login and at each refresh, so the data can be 15 minutes old. With cookies it runs on every
  request instead.
- The client can read it, but not change it. No secrets, and keep it small.
- An error in `load` stops the login. If a user may have no company, return a default.

## Tokens without accounts

`auth.stateless_token_pair(id, username, role)` signs tokens without saving a login, for example if your users
live somewhere else. **They cannot be revoked**: logging out or blocking has no effect until they expire. For
users in `Accounts`, use `issue_tokens`.

`auth.generate_token(id, data, duration)` signs any other data.
