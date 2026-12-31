# smith-auth

Users and login for [Actix Web](https://actix.rs), with any database.

You get registration, login, logout, forgotten passwords, invitations, roles, teams, "Log in with Google" and
two-factor login, with your own data and rules. It runs inside your app, so there is no extra server and no service to pay for.

Login for a whole app, with routes to register, log in, reset passwords and so on:

```rust
use actix_web::web::{self, ServiceConfig};
use smith_auth::{Accounts, AuthRoutes, SessionConfig};

fn routes(cfg: &mut ServiceConfig, accounts: Accounts) {
    let auth = AuthRoutes::cookies(accounts, SessionConfig::default()); // or `tokens`
    cfg.service(web::scope("/auth").configure(auth.routes()))
        .service(web::scope("/posts").wrap(auth.login_required())/* your routes */);
}
```

And in your handlers:

```rust
use smith_auth::{AuthError, CurrentUser, Permission};

const EDIT_POSTS: Permission = Permission::new("edit_posts");

async fn edit_post(user: CurrentUser) -> Result<String, AuthError> { // 401 without a login
    user.require(EDIT_POSTS)?; // 403 without the permission
    Ok(format!("edited by {}", user.id))
}
```

**New here? Start with [getting started](docs/getting-started.md)**, a complete app to copy, and then read
[how it works](docs/how-it-works.md).

## Guides

| I want to... | Read |
|---|---|
| See a complete app | [Getting started](docs/getting-started.md) |
| Have all routes ready-made, and call them from my page | [Ready-made routes](docs/routes.md) |
| Ask users for my own data, invite people, set my own rules | [Making it yours](docs/personalization.md) |
| Understand what happens inside | [How it works](docs/how-it-works.md) |
| Verify emails, reset passwords, change settings | [Users, passwords and emails](docs/accounts.md) |
| Send emails with Google or Microsoft, change them, and write your own | [Sending emails](docs/emails.md) |
| Choose between JWT and cookies, or put my own data in the token | [Tokens and sessions](docs/tokens-and-sessions.md) |
| Decide who may do what, or block users | [Roles and permissions](docs/roles.md) |
| Have groups with their own roles | [Teams](docs/teams.md) |
| Log in with Google, GitHub or Discord | [Providers](docs/providers.md) |
| Ask for a code from a phone | [Two-factor login](docs/two-factor.md) |
| Use my own database | [Databases](docs/databases.md) |
| Go live, and know the limits | [Production](docs/production.md) |

Every function is described on [docs.rs](https://docs.rs/smith-auth).

## Everything in one place

`accounts` is an `Accounts` from `Accounts::builder(users, sessions).build()?`, and `user` the `CurrentUser` of a request.

| | |
|---|---|
| All of it as routes | `AuthRoutes::cookies(accounts, config)` or `AuthRoutes::tokens(accounts, jwt)` |
| Register, log in | `accounts.register(registration, ip)`, `accounts.login(name, password, ip)` |
| Stay logged in | `accounts.issue_tokens(&auth, &user)` or `accounts.start_session(&user, ttl)` |
| Log in without a password | `accounts.as_system().log_in(&user.id)`, such as right after `register` |
| Log out | `accounts.logout(&user)`, `accounts.logout_everywhere(&user.id)` |
| Passwords | `accounts.change_password(...)`, `request_password_reset(...)`, `reset_password(...)` |
| Is it really them? | `accounts.check_password(&user, password)`, before something important |
| May they do this? | `user.require(PERMISSION)?`, or `accounts.require_now(&user, PERMISSION)` for the latest |
| Someone acts on another user | `accounts.acting_as(&user).block(...)`, `delete_user`, `change_role`, `create_user`, `invite` |
| The app acts by itself | `accounts.as_system()`, the same without checks |
| My own data about users | `.with_user_data(...)`, before `.build()?` |
| Know when something happens | `.with_events(...)`, before `.build()?` |
| Teams | `accounts.teams().member(&team_id, &user)`, then `member.require(PERMISSION)?` |

## Databases

PostgreSQL, SQLite and Turso are ready: `cargo add smith-auth --features sqlite`. Pass the connections that your app
already has, and `SqlStore` creates its own tables next to yours. Everything can also run in memory, to try it out.

For MongoDB, the stores are in [`cargo-smith`](https://crates.io/crates/cargo-smith), which can also generate a whole
project with login. For another database, implement [two small traits](docs/databases.md#writing-your-own).

## Good to know

- Requires Rust 1.88.
- The feature `oauth` adds Google, GitHub and Discord, and `postgres`, `sqlite` or `turso` a database.
  `smtp` and `microsoft` send your emails. Everything else is always there.
- This is a young crate without an outside audit. Its [limits](docs/production.md#what-it-does-not-do) are
  written down.

## License

MIT
