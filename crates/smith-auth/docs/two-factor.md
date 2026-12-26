# Two-factor login

A stolen password is not enough: users also type six digits from an app on their phone, such as Google
Authenticator, Authy or 1Password. Each user decides whether to turn it on, unless their role
[needs it](personalization.md#two-factor-login-for-admins).

Try it with your own phone first: `cargo run -p smith-auth --example two_factor`, in the repository.

## Set up

```rust
use smith_auth::{Accounts, AuthError, MemoryTwoFactor};

/// The key has at least 32 bytes. Create it once with `openssl rand -hex 32`, and keep it with
/// your other secrets. If it changes, only recovery codes still work.
fn set_up(accounts: Accounts, key: &str) -> Result<Accounts, AuthError> {
    accounts.with_two_factor(MemoryTwoFactor::default(), "My App", key)
}
```

`MemoryTwoFactor` forgets everything when the app stops. In production, pass a [store for your database](databases.md).

## Turning it on

```rust
use smith_auth::{Accounts, AuthError, CurrentUser};

/// 1. The user types their password. Show the answer as a QR code to scan.
async fn start(accounts: &Accounts, user: &CurrentUser, password: &str) -> Result<String, AuthError> {
    accounts.start_two_factor(user, Some(password)).await
}

/// 2. They type the first code, and it is on. Show the 10 recovery codes: you cannot do it later.
async fn confirm(
    accounts: &Accounts,
    user: &CurrentUser,
    code: &str,
) -> Result<Vec<String>, AuthError> {
    accounts.confirm_two_factor(user, code).await
}
```

**Draw the QR code yourself**, for example with the crate `qrcode`. The address in it is secret, so never send it
to a website that makes QR codes.

## Logging in

`login` now has two possible answers. This example also needs `cargo add serde_json`:

```rust
use actix_web::{HttpRequest, HttpResponse, web};
use serde::Deserialize;
use serde_json::json;
use smith_auth::{Accounts, AuthError, AuthService, Login, client_ip};

#[derive(Deserialize)]
struct LoginForm {
    name: String,
    password: String,
}

#[derive(Deserialize)]
struct CodeForm {
    token: String,
    code: String,
}

async fn login(
    accounts: web::Data<Accounts>,
    auth: web::Data<AuthService>,
    body: web::Json<LoginForm>,
    req: HttpRequest,
) -> Result<HttpResponse, AuthError> {
    let ip = client_ip(&req, false);
    match accounts.login(&body.name, &body.password, ip).await? {
        Login::Done(user) => {
            let tokens = accounts.issue_tokens(&auth, &user).await?;
            Ok(HttpResponse::Ok().json(tokens))
        }
        // Not logged in yet. The client asks for the code.
        Login::CodeNeeded(token) => Ok(HttpResponse::Ok().json(json!({ "code_needed": token }))),
    }
}

async fn code(
    accounts: web::Data<Accounts>,
    auth: web::Data<AuthService>,
    body: web::Json<CodeForm>,
    req: HttpRequest,
) -> Result<HttpResponse, AuthError> {
    let user = accounts
        .finish_login(&body.token, &body.code, client_ip(&req, false))
        .await?;
    let tokens = accounts.issue_tokens(&auth, &user).await?;
    Ok(HttpResponse::Ok().json(tokens))
}
```

| Answer of `finish_login` | What the client does |
|---|---|
| 403 | Wrong code. Ask again, with the same token |
| 401 | The token expired after 5 minutes, or was used. Back to the password |
| 429 | 5 wrong codes. Wait, up to 15 minutes |

Logins with [Google and others](providers.md) need the code too: `done.login` is the same `Login`.

## When something goes wrong

| | |
|---|---|
| Lost phone | A recovery code works in place of the six digits, once each. Then turn it off, and on again with the new phone |
| Forgot the password | Resetting it does **not** skip the code. Otherwise a stolen email would be enough |
| Someone registered with your email | They cannot turn it on, because it needs a verified email. Your password reset removes it if it was on already |
| Lost the phone and the recovery codes | An admin calls `accounts.acting_as(&admin).disable_two_factor(&id)`, after making sure who is asking. It logs the user out everywhere |
| Wants it off | `accounts.disable_two_factor(&user, password, &code)`, with both |

- Admins need the permission `DISABLE_TWO_FACTOR`, and cannot do it for themselves.
- Users are told by email when it is turned on or off, with the messages `TwoFactorEnabled` and
  `TwoFactorDisabled`.
- `accounts.has_two_factor(&user.id)` tells whether it is on, for a settings page.
