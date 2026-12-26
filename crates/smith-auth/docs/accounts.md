# Users, passwords and emails

- [Registering and logging in](#registering-and-logging-in)
- [Emails: verifying and resetting passwords](#emails)
- [Changing and deleting accounts](#changing-and-deleting-accounts)
- [Hiding who has an account](#hiding-who-has-an-account)
- [Settings](#settings)

## Registering and logging in

The [ready-made routes](routes.md) do everything on this page. It explains the details, and how to call `Accounts`
yourself.


- Users can log in with their username or their email. Both ignore case. With `login_with_email_only`, only the
  email works.
- Usernames have 3 to 64 ASCII letters, digits or `. _ - +`, or [as you decide](personalization.md#usernames). Passwords have at least 8 characters, and at
  most 72 bytes, the limit of bcrypt.
- To ask for more, such as their company, see [your own data](personalization.md#your-own-data-about-users).
- `register` always gives the role `user`. For another one, see [roles](roles.md).
- **Pass the client's address** with `client_ip(&req, false)`. Failed logins are then limited per address.
  With `None`, anyone could lock a user out by failing on purpose.
- Use `client_ip(&req, true)` behind a reverse proxy such as nginx, and only then.

### The first administrator

There is no special account. Register like everyone, and then give yourself the role, with a command that only
someone on the server can run:

```rust
use smith_auth::{Accounts, AuthError, Role};

/// Call it from `main` for `my-app make-admin ana`, and then exit. Never from a route.
async fn make_admin(accounts: &Accounts, name: &str) -> Result<(), AuthError> {
    let user = accounts.find_user(name).await?;
    let user = user.ok_or(AuthError::NotFound("no such user, register first"))?;
    let system = accounts.as_system();
    system.change_role(&user.id, Role::SUPER_ADMIN).await?;
    Ok(())
}
```

Projects made with `cargo-smith new --auth` have it already: `cargo run -- make-admin ana`. From then on, admins
can promote others in the app, with [`acting_as`](roles.md#acting-on-other-users).

## Emails

The crate decides what to send and to whom. You send it, by implementing `Mailer`:

```rust
use smith_auth::{Email, MailError, Mailer, Message, async_trait};

struct MyMailer;

#[async_trait]
impl Mailer for MyMailer {
    async fn send(&self, email: Email) -> Result<(), MailError> {
        let text = match &email.message {
            Message::VerifyEmail { token, code } => {
                format!("Open https://example.com/verify?token={token} or type in {code}")
            }
            Message::ResetPassword { token } => {
                format!("New password: https://example.com/reset?token={token}")
            }
            Message::Invited { token } => {
                format!("Join us: https://example.com/invitation?token={token}")
            }
            Message::PasswordChanged => "Your password was changed. Not you? Reset it.".into(),
            Message::AlreadyRegistered => "You already have an account. Log in instead.".into(),
            // `Message` can get more variants, so there must be an answer for the rest.
            _ => return Err(MailError("no text for this message".into())),
        };
        send_with_your_service(&email.to, &text)
            .await
            .map_err(MailError)
    }
}

async fn send_with_your_service(to: &str, text: &str) -> Result<(), String> {
    todo!("SMTP, or a service, to {to}: {text}")
}
```

Then turn it on with `.with_email(MemoryVerifications::default(), MyMailer)`, or with your [database](databases.md).

### Verifying an email

`register` sends the first message. The link and the code both work, with the password:

```rust
use std::net::IpAddr;

use smith_auth::{Accounts, AuthError};

async fn verify(accounts: &Accounts, token: &str, ip: Option<IpAddr>) -> Result<(), AuthError> {
    // From the link:
    accounts.verify_email(token, "correct horse", ip).await?;
    // Or typed in:
    accounts
        .verify_email_code("ana@example.com", "123456", "correct horse", ip)
        .await?;
    // Another message, for someone who is not logged in:
    accounts.resend_verification("ana@example.com", ip).await
}
```

- **Why the password?** Someone could register with your email and wait for you to click the link. They
  would then share the account with you.
- The link should open a page of yours that asks for the password, and posts it with the token.
- The link works for 24 hours, and the code for 10 minutes and 5 attempts. You can
  [change that](personalization.md#how-long-links-and-codes-work). An address gets at most one message a minute, and 5
  while the links still work.
- For a user who is logged in, `verify_own_email(&user, code)` needs no password.
- Users can log in before verifying, unless you set `verified_email_required`. Until then the email may belong to
  someone else, so they cannot turn on two-factor login or connect Google.
- `login_required` of the [ready-made routes](routes.md#verifying-the-email-first) lets nobody in before that. **With your
  own middleware**, call `user.require_verified_email()?` where it matters.

### Forgotten passwords

```rust
use std::net::IpAddr;

use smith_auth::{Accounts, AuthError};

async fn forgot(accounts: &Accounts, email: &str, ip: Option<IpAddr>) -> Result<(), AuthError> {
    accounts.request_password_reset(email, ip).await
}

async fn reset(accounts: &Accounts, token: &str, new: &str) -> Result<(), AuthError> {
    accounts.reset_password(token, new).await
}
```

- Always answer `forgot` the same: "if this email has an account, a message is on its way".
- The link works once, for an hour. An address gets at most one a minute, and 3 that still work.
- A reset ends all logins, disconnects [Google and others](providers.md), and verifies the email. It does not
  turn off [two-factor login](two-factor.md), unless the email was never verified before.

## Changing and deleting accounts

```rust
use smith_auth::{Accounts, AuthError, CurrentUser};

async fn my_account(accounts: &Accounts, user: &CurrentUser) -> Result<(), AuthError> {
    // Ends all logins, also this one
    accounts
        .change_password(&user.id, "correct horse", "battery staple")
        .await?;
    accounts.change_username(&user.id, Some("ana_maria")).await?;
    accounts.logout(user).await?; // this device
    accounts.logout_everywhere(&user.id).await?;
    accounts.as_system().delete_user(&user.id).await?;
    Ok(())
}
```

- Refer to users by `user.id` in your own data. Usernames can change, and the old one is free for others.
- `as_system()` checks nothing. Use it for the user's own account, as here, or for what the app does by itself.
  To block or delete **someone else**, see [acting on others](roles.md#acting-on-other-users).
- Deleting a user does not touch your own data about them, except for their
  [profile](personalization.md#your-own-data-about-users). `Event::Deleted` tells you when to delete the rest.
- Changing the email is not possible yet.

## Hiding who has an account

With `verified_email_required` and `with_email`, strangers cannot find out whether an email has an account:

- `register` returns `None` for a taken email, and tells its owner by email. **Answer the same as for a new
  user.**
- `login` does not say whether the account, the password or the verification is the problem.
- Emails are sent after answering, so the time does not tell either.

Usernames are public: `register` always reports a taken one.

## Settings

```rust
use smith_auth::{Accounts, AccountsConfig, MemorySessions, MemoryUsers};

fn accounts() -> Accounts {
    let config = AccountsConfig {
        username_required: false, // log in with only an email
        verified_email_required: true,
        min_password_length: 12,
        ..Default::default()
    };
    Accounts::with_config(MemoryUsers::default(), MemorySessions::default(), config)
}
```

| Setting | Default | |
|---|---|---|
| `username_required`, `email_required` | `true` | What `register` asks for. Every user needs at least one |
| `verified_email_required` | `false` | No login before the email is verified |
| `min_password_length` | 8 | |
| `min_username_length`, `max_username_length` | 3 and 64 | See [usernames](personalization.md#usernames) |
| `reserved_usernames` | none | Names that users cannot choose |
| `registration_open` | `true` | See [who may register](personalization.md#who-may-register) |
| `allowed_email_domains` | none, so all | Only these can register |
| `times` | | [How long links and codes work](personalization.md#how-long-links-and-codes-work) |
| `login_limits` | 10, 50 and 100 in 15 minutes | Failed logins for one account from one address, for all accounts from one address, and for one account from everywhere |
| `request_limits` | 30 in 15 minutes | Registering, asking for emails and trying codes, from one address |
| `access_ttl`, `refresh_ttl` | 15 minutes, 7 days | How long JWTs work |
| `admins_enter_teams` | `false` | See [teams](teams.md) |

After 100 failures for one account, only addresses where the user logged in during the last 30 days can still
try. A password reset lifts this.
