# Making it yours

Every app is different. All of this is optional: without it, everything works as in the other guides.

- [Your own data about users](#your-own-data-about-users)
- [Who may register](#who-may-register)
- [Usernames](#usernames)
- [How long links and codes work](#how-long-links-and-codes-work)
- [Knowing what happens](#knowing-what-happens)
- [Two-factor login for admins](#two-factor-login-for-admins)
- [What users still have to do](#what-users-still-have-to-do)

## Your own data about users

Say what you want to know, and store it in a table of your own:

```rust
use serde::{Deserialize, Serialize};
use smith_auth::{AccountsBuilder, AuthError, UserData, UserRecord, async_trait};

#[derive(Serialize, Deserialize)]
struct Profile {
    company: String,
    phone: Option<String>,
}

struct Profiles; // with your database

#[async_trait]
impl UserData for Profiles {
    /// What users send
    type Form = Profile;
    /// What they see of themselves
    type Profile = Profile;

    async fn check(&self, form: &Profile) -> Result<(), AuthError> {
        if form.company.trim().is_empty() {
            return Err(AuthError::InvalidProfile("which company?".into()));
        }
        Ok(())
    }

    async fn save(&self, user: &UserRecord, form: Profile) -> Result<(), AuthError> {
        todo!("INSERT INTO profiles for {}", user.id)
    }

    async fn load(&self, user: &UserRecord) -> Result<Option<Profile>, AuthError> {
        todo!("SELECT the profile of {}, or None", user.id)
    }

    async fn delete(&self, user_id: &str) -> Result<(), AuthError> {
        todo!("DELETE the profile of {user_id}")
    }
}

fn set_up(accounts: AccountsBuilder) -> AccountsBuilder {
    accounts.with_user_data(Profiles)
}
```

Then `/register` takes it inside `profile`, and `/me` shows it there:

```json
{ "username": "ana", "email": "ana@example.com", "password": "correct horse",
  "profile": { "company": "Acme" } }
```

- **Is a field required, as `company` here?** Then everyone needs a profile. Users without one, for example from
  Google, can log in but get a 403 with the code `profile_needed`, until they send it to `POST /profile`:
  `{ "company": "Acme" }`. With only optional fields, nobody has to.
- **Put only what users may decide themselves in `Form`.** With a field such as `plan`, they could choose it. If
  they should see more than they send, use two types.
- If `save` fails, the user is not registered either. Only with `verified_email_required` they are, and are asked
  again later, because the answer must not tell whether the email was taken.
- To change a profile later, write your own route, because only you know what may change.
- To have a value at hand in every handler, add it to the [token](tokens-and-sessions.md#your-own-data-in-the-token)
  too.

## Who may register

| In `AccountsConfig` | Who can come in |
|---|---|
| Nothing | Everyone |
| `allowed_email_domains: vec!["company.com"]` | Everyone with such an email, also with Google. They must verify it, so the app does not start without [`with_email`](accounts.md#emails) |
| `registration_open: false` | Only people you invite. There is no `/register`, and Google only logs in users who exist |

### Invitations

```rust
use smith_auth::{Accounts, AuthError, CurrentUser, Role};

async fn invite(accounts: &Accounts, admin: &CurrentUser, email: &str) -> Result<(), AuthError> {
    accounts.acting_as(admin).invite(email, Role::USER).await?;
    Ok(())
}
```

They get the email `Message::Invited`, with a link to a page of yours. It asks for a password, and sends
`{ "token", "password" }` to `POST /invitation`. This also verifies the email.

- Whoever invites needs the permission `CREATE_USERS`, and cannot give a role
  [above their own](roles.md#acting-on-other-users).
- The link works once, for 7 days. Invite them again to send another, or delete the user to take it back.
- **The first admin of a closed app** comes from a command on the server:
  `accounts.as_system().invite(email, Role::SUPER_ADMIN)`.
- People you invite can have any email, also with `allowed_email_domains`.

## Usernames

```rust
use smith_auth::AccountsConfig;

fn config() -> AccountsConfig {
    AccountsConfig {
        min_username_length: 4,
        max_username_length: 20,
        reserved_usernames: vec!["admin", "support"],
        ..Default::default()
    }
}
```

- These are for new names. Users who have another one already keep it.
- Nobody can choose a reserved name, in upper or lower case. You can still give it with `create_user`. Similar names,
  such as `admin1`, are allowed.

## How long links and codes work

Change one with `times: Times { reset_link: ..., ..Default::default() }` in `AccountsConfig`:

| | Default | At most |
|---|---|---|
| `verify_link` | 24 hours | 7 days |
| `verify_code`, the six digits in the same email | 10 minutes | 1 hour |
| `reset_link`, for a forgotten password | 1 hour | 24 hours |
| `invitation` | 7 days | 30 days |
| `login_code`, to type the code of the phone | 5 minutes | 15 minutes |
| `two_factor_setup`, to scan the QR code | 10 minutes | 1 hour |
| `provider_login`, to come back from Google | 10 minutes | 1 hour |

The app does not start with zero, or with more than the maximum. The codes of the phone itself always change every
30 seconds, as the apps for it expect. How long logins last is in `access_ttl` and `refresh_ttl`, or in the `ttl` of
`SessionConfig`.

## Knowing what happens

```rust
use smith_auth::{AccountsBuilder, Event, Events, async_trait};

struct MyEvents; // with your database

#[async_trait]
impl Events for MyEvents {
    async fn on_event(&self, event: Event) {
        match event {
            Event::Registered(user) => println!("create the first board of {}", user.id),
            Event::LoggedIn(user) => println!("add a line to the history of {}", user.id),
            Event::Deleted(user_id) => println!("delete the files of {user_id}"),
            _ => {}
        }
    }
}

fn set_up(accounts: AccountsBuilder) -> AccountsBuilder {
    accounts.with_events(MyEvents)
}
```

There are also `PasswordChanged`, `Blocked` and `LoggedOut`.

`LoggedOut` tells you to close what a user still has open, such as a WebSocket. It has the `user_id`, and the
`session_id` if only one login ended. It comes after a logout, a password change, a block and more, sometimes twice.
**It does not come when a login expires**, so look at that yourself for connections that stay open for days.

- It has happened already, so you cannot prevent it here.
- The user waits until you are done. Start slow work in a task of its own.

## Two-factor login for admins

```rust
use smith_auth::{AccountsBuilder, MemoryTwoFactor, Role};

fn set_up(accounts: AccountsBuilder, key: &str) -> AccountsBuilder {
    accounts
        .with_two_factor(MemoryTwoFactor::default(), "My App", key)
        .require_two_factor_for(&[Role::SUPER_ADMIN, Role::ADMIN])
}
```

Until they turn it on, they can log in and set it up, but nothing else. They have no permissions either, however you
check them. With JWTs, someone who was just promoted keeps their old token until the next refresh.

## What users still have to do

`login_required` lets a user in once everything is done, in this order. Until then it answers 403:

| `code` | Send them to |
|---|---|
| `email_not_verified` | `/verify/code` |
| `two_factor_needed` | `/two-factor/start` |
| `profile_needed` | `/profile` |

`/me` and every login have the same code in `next_step`, or `null` if they are done. So your page knows what to show
without trying.

- With tokens, refresh them after each step.
- For a route that should work before, such as deleting the account, use `.allow_unverified()`, or
  `.allow_incomplete()` for users who must have verified their email.
- **With your own middleware**, call `user.require_verified_email()?`, `require_two_factor()?` and
  `require_profile()?`.
