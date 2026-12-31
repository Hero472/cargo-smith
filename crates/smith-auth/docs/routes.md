# Ready-made routes

`AuthRoutes` gives your app all the routes for accounts. They only speak JSON, so they work with any page or
mobile app.

- [Setting it up](#setting-it-up)
- [The routes](#the-routes)
- [What a login answers](#what-a-login-answers)
- [Verifying the email first](#verifying-the-email-first)
- [Google and others](#google-and-others)
- [Writing your own](#writing-your-own)

## Setting it up

```rust
use actix_web::web::{self, ServiceConfig};
use smith_auth::{Accounts, AuthRoutes, CurrentUser, SessionConfig};

async fn my_notes(user: CurrentUser) -> String {
    format!("the notes of {}", user.id)
}

fn routes(cfg: &mut ServiceConfig, accounts: Accounts) {
    let auth = AuthRoutes::cookies(accounts, SessionConfig::default());
    cfg.service(web::scope("/auth").configure(auth.routes())).service(
        web::scope("/notes")
            .wrap(auth.login_required())
            .route("", web::get().to(my_notes)),
    );
}
```

| | `AuthRoutes::cookies` | `AuthRoutes::tokens` |
|---|---|---|
| For | Websites | Mobile apps and other programs |
| The client | Does nothing, the browser keeps the cookie | Keeps two tokens, and sends `Authorization: Bearer ...` |
| Other websites | Refused, also by `login_required` | Have no tokens |

For both, create one of each with the same `Accounts`, in two scopes. If you serve a website on `http://localhost`
while developing, some browsers need `secure: false` in the `SessionConfig`.

| Option | Use it when |
|---|---|
| `.behind_proxy()` | A reverse proxy such as nginx is in front. **Without it all users share the same limits**, and the log warns |
| `.behind_proxies(2)` | Two are in front, such as Cloudflare and the proxy of your host |
| `.allowed_origins(["https://app.example.com"])` | The website has another address than the API. It needs CORS too |
| `.after_provider("/welcome")` | Users should come back to another page than `/` after Google |

Rules such as `login_with_email_only` are in [`AccountsConfig`](accounts.md#settings), so they are the same
everywhere.

## The routes

You only get the routes of what you turned on in `Accounts`. **In** says who can use them: `-` is everyone, `login`
needs a login, and `verified` needs a [verified email](#verifying-the-email-first) too.

| Route | In | Send | Answer |
|---|---|---|---|
| `POST /register` | - | `username`, `email`, `password`, and `profile` if you [ask for one](personalization.md#your-own-data-about-users) | 201, [a login](#what-a-login-answers) |
| `POST /login` | - | `login` (username or email), `password` | [a login](#what-a-login-answers) |
| `POST /logout`, `POST /logout-everywhere` | login | | 204 |
| `GET /me` | login | | the user, for a settings page |
| `PUT /username` | verified | `username` | the user |
| `PUT /password` | verified | `current_password`, `new_password` | [a login](#what-a-login-answers). Other devices are logged out |
| `POST /refresh`, only with tokens | - | `refresh_token` | `access_token`, `refresh_token` |
| **`with_email`** | | | |
| `POST /verify` | - | `token` from the link, `password` | 204 |
| `POST /verify/code` | login | `code` | 204. With tokens, refresh them now |
| `POST /verify/resend` | login | | 204 |
| `POST /password/forgot` | - | `email` | 204, also if there is no account |
| `POST /password/reset` | - | `token` from the link, `new_password` | 204, then log in |
| `POST /invitation` | - | `token` from the link, `password` | 204, then log in. See [invitations](personalization.md#invitations) |
| **`with_user_data`** | | | |
| `POST /profile` | verified | your own fields | the user. Once, for users who have none. With tokens, refresh them now |
| **`with_two_factor`** | | | |
| `POST /login/code` | - | `token` from the login, `code` | [a login](#what-a-login-answers) |
| `POST /two-factor/start` | verified | `password` | `url` to draw as a QR code, `secret` to type in |
| `POST /two-factor/confirm` | verified | `code` | `recovery_codes`, only shown now |
| `POST /two-factor/disable` | verified | `password`, `code` | 204 |
| **`with_providers`** | | | [see below](#google-and-others) |

Errors are `{"message": "...", "code": "..."}`. The message is for people. The code never changes, so use it in your
page: `username_taken`, `email_taken`, `password_too_short`, `invalid_profile`, `email_not_verified`,
`too_many_attempts`, `blocked`, `unauthorized` and others, listed in `AuthError::code`.

Send bodies as JSON, also when everything in them is optional.

## What a login answers

Look at `status`:

| `status` | What now |
|---|---|
| `logged_in` | `user` is who. If its `next_step` is not `null`, they [still have to do something](personalization.md#what-users-still-have-to-do). With tokens, there is also `access_token` and `refresh_token` |
| `code_needed` | Ask for the code of the phone, and send it with this `token` to `/login/code`, within 5 minutes |
| `check_your_email` | Only from `/register` with `verified_email_required` |

## Verifying the email first

After `with_email`, users who register are logged in at once, but `login_required` answers 403 with the code
`email_not_verified` until they verify. Before that, they can only look at `/me`, verify and log out.

- For one of your routes that should work before, use `auth.login_required().allow_unverified()`.
- To let users in without verifying, set `verified_email_only: false` in `AccountsConfig`. Turning on two-factor login
  or connecting Google needs a verified email in any case, because the email could belong to someone else.
- `/register` has to say that an email is taken, so strangers can find out who has an account. If that is a secret in
  your app, set [`verified_email_required`](accounts.md#hiding-who-has-an-account). Then there is no login at all
  before verifying, `/verify/code` takes `email`, `code` and `password`, and `/verify/resend` takes `email`.

## Google and others

Give the provider the address of the callback, for example `https://example.com/auth/providers/google/callback`.

**With cookies**, "Log in with Google" is a normal link to `/auth/providers/google/login`. The user comes back to your
page, with the result after the `#`:

| Your page opens with | |
|---|---|
| `/#status=logged_in` or `registered` | They are in. New users have no username yet, see `/me` |
| `/#status=code_needed&token=...` | Ask for the code, as after a login |
| `/#status=connected` | It was a user who connected it to their account |
| `/#status=error&code=account_exists` | They have an account with this email. They log in to it, and connect Google there |

**With tokens**, `POST /providers/google/login` answers a `url` to open, and sets a cookie that your app has to keep. The
callback address is a page of your app, which sends the `code` and `state` it receives to
`POST /providers/google/callback`, with that cookie. The answer is [a login](#what-a-login-answers).

Each provider has one callback address. For a website and a mobile app, create two `Accounts` with the same stores,
and each its own addresses.

| Route | In | Send | Answer |
|---|---|---|---|
| `GET /providers` | - | | the names, to show the buttons |
| `POST /providers/google/connect` | verified | `password` | `url` to open |
| `POST /providers/google/disconnect` | verified | `password` | 204 |

Users without a password leave it out, and must have logged in within the last 10 minutes.

## Writing your own

Teams, administration and deleting an account are not included, because each app does them differently. Deleting also has to
remove what your app stored, unless your [events](personalization.md#knowing-what-happens) do:

```rust
use actix_web::{HttpResponse, web};
use serde::Deserialize;
use smith_auth::{Accounts, AuthError, CurrentUser};

#[derive(Deserialize)]
struct Form {
    password: Option<String>,
}

async fn delete_account(
    accounts: web::Data<Accounts>,
    user: CurrentUser,
    form: web::Json<Form>,
) -> Result<HttpResponse, AuthError> {
    accounts.check_password(&user, form.password.as_deref()).await?;
    accounts.as_system().delete_user(&user.id).await?;
    // and now your own data about them
    Ok(HttpResponse::NoContent().finish())
}
```

If a ready-made route does not suit you, write that one too. `Accounts` does all the work, so they are short. This is a
whole app without `AuthRoutes`:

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
    let accounts = Accounts::builder(MemoryUsers::default(), MemorySessions::default()).build()?;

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
