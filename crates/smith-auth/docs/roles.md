# Roles and permissions

Every user has **one role**. A role has **permissions**. Your handlers ask for a permission, never for a role:
when editors may do something new, you change one list and no handlers.

## 1. Define them

```rust
use smith_auth::{AccountsBuilder, Permission, Role};

const EDIT_POSTS: Permission = Permission::new("edit_posts");
const DEPLOY: Permission = Permission::new("deploy");

const EDITOR: Role = Role::new("editor").can(&[EDIT_POSTS]);
const DEVELOPER: Role = Role::new("developer").can(&[DEPLOY]);

fn set_up(accounts: AccountsBuilder) -> AccountsBuilder {
    accounts.with_roles(&[EDITOR, DEVELOPER])
}
```

These always exist:

| Role | Can |
|---|---|
| `Role::SUPER_ADMIN` | Do everything. The last one cannot be removed or blocked |
| `Role::ADMIN` | Do everything, except to admins and super admins |
| `Role::USER` | Nothing special. Every new account gets it |

Admins have every permission. One that you give to no role is only for them.

The database holds the names, so do not rename a role that is in use.

## 2. Ask for them

In a handler:

```rust
use smith_auth::{AuthError, CurrentUser, Permission};

const EDIT_POSTS: Permission = Permission::new("edit_posts");

async fn edit_post(user: CurrentUser) -> Result<String, AuthError> {
    user.require(EDIT_POSTS)?; // or answer 403
    Ok(format!("edited by {}", user.id))
}
```

Or for a group of routes, so that no handler can forget it. The login goes **last**, because Actix runs the last
`wrap` first:

```rust
use actix_web::web;
use smith_auth::{AuthService, JwtMiddleware, Permission, RequirePermission};

fn admin_pages(cfg: &mut web::ServiceConfig, auth: AuthService) {
    cfg.service(
        web::scope("/admin")
            .wrap(RequirePermission::new(Permission::VIEW_USERS))
            .wrap(JwtMiddleware::new(auth)),
    );
}
```

`user.can(EDIT_POSTS)` answers `true` or `false` instead.

**For sensitive actions**, such as payments, use `accounts.require_now(&user, REFUND).await?`. With JWTs, the
others trust the token, which can be 15 minutes old. This one asks the database, and also stops users who were
blocked or logged out.

## Acting on other users

```rust
use smith_auth::{Accounts, AuthError, CurrentUser};

async fn moderate(
    accounts: &Accounts,
    user: &CurrentUser,
    other_id: &str,
) -> Result<(), AuthError> {
    let me = accounts.acting_as(user);
    me.block(other_id, None, Some("spam")).await?;
    me.unblock(other_id).await?;
    me.change_role(other_id, accounts.find_role("editor")?).await?;
    me.delete_user(other_id).await?;
    Ok(())
}
```

It answers 403 unless all of this is true:

1. **They have the permission**: `BLOCK_USERS`, `DELETE_USERS`, `CREATE_USERS`, `CHANGE_ROLES` or
   `DISABLE_TWO_FACTOR`, all in `Permission`.
2. **They have power over the other user.** Your own roles have it over `USER` only. To put one above others,
   name them with `manages`.
3. **They give nothing away that they lack.** Nobody can give a role with more permissions than their own.

```rust
use smith_auth::{Permission, Role};

const EDITOR: Role = Role::new("editor").can(&[Permission::BLOCK_USERS]);
const TEAM_LEAD: Role = Role::new("team_lead")
    .can(&[Permission::BLOCK_USERS, Permission::CHANGE_ROLES])
    .manages(&[EDITOR]);
```

An editor here can block normal users, but not another editor. A team lead can block editors too.

### `acting_as` or `as_system`?

| | |
|---|---|
| `accounts.acting_as(&user)` | **Someone asked** for something about another user. Checks who asks |
| `accounts.as_system()` | **The app** does it by itself, such as a nightly job. Checks nothing |

If the request came from a person and is about someone else, it is always `acting_as`.

## When a change counts

| | JWT | Cookie session |
|---|---|---|
| New role, for `user.require` | At the next refresh, after 15 minutes at most | At once |
| New role, for `require_now` and `acting_as` | At once | At once |
| Blocked | No new logins or refreshes. An access token works until it expires | At once |
