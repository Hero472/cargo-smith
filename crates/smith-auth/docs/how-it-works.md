# How it works

## The pieces

| Piece | What it is |
|---|---|
| `Accounts` | What you call. It has the rules, and no database of its own |
| `UserStore`, `SessionStore` and other stores | Where things are saved. `Memory...` for trying things out, or your database |
| `AuthService` | Signs and checks tokens. Only needed with JWTs |
| `AuthRoutes` | [Ready-made routes](routes.md) that call `Accounts`, and `login_required` for yours |
| `JwtMiddleware` or `SessionMiddleware` | Checks each request, and finds out who made it |
| `CurrentUser` | Who made this request, in your handlers |
| `UserRecord` | A user as saved in the database, with email and password hash. It cannot be sent to clients by accident |

You create one `Accounts` when the app starts, and turn on what you need:

```rust
use smith_auth::{
    Accounts, AuthError, Mailer, MemorySessions, MemoryTeams, MemoryTwoFactor, MemoryUsers,
    MemoryVerifications, Permission, Role,
};

const EDIT_POSTS: Permission = Permission::new("edit_posts");
const EDITOR: Role = Role::new("editor").can(&[EDIT_POSTS]);

fn accounts(mailer: impl Mailer, key: &str) -> Result<Accounts, AuthError> {
    Accounts::builder(MemoryUsers::default(), MemorySessions::default()) // always
        .with_roles(&[EDITOR]) // your own roles
        .with_email(MemoryVerifications::default(), mailer) // verify emails, reset passwords
        .with_teams(MemoryTeams::default(), &[EDITOR]) // roles that count in one team
        .with_two_factor(MemoryTwoFactor::default(), "My App", key) // codes from a phone
        .build()
}
```

Everything between the first line and `build` is optional, in any order. `build` checks that it fits together, and says
what to change if not. So a mistake stops the app when it starts, and not a user later. A feature that you did not turn on answers with an error that
names the missing `with_...`.

## What a login is

A login is one row in the `SessionStore`: which user, since when, and until when. Someone logged in on a phone
and a laptop has two. **Logging out deletes the row**, and logging out everywhere deletes all of the user's.

The client gets something that points to that row. There are two kinds:

| | JWT | Cookie session |
|---|---|---|
| Call after `login` | `issue_tokens` | `start_session` |
| The client keeps | An access token (15 minutes) and a refresh token (30 days, renewed with use) | A cookie (30 days, renewed with use) |
| Suits | Mobile apps, APIs | Websites |
| Each request | Checks a signature, without the database | Reads the login and the user |
| A logout, block or new role counts | When the access token expires, after 15 minutes at most | At once |

Your handlers are the same for both. More in [tokens and sessions](tokens-and-sessions.md).

## What happens when...

**Someone registers**
1. The username, email and password are checked, and the client's address is limited.
2. The password is hashed with bcrypt. The password itself is never saved.
3. The user is saved with the role `user`. The database refuses names and emails that are taken.
4. With `with_email`, they get a message to verify the email.

**Someone logs in**
1. The attempt is counted, before looking at the password. Too many answer 429.
2. The user is found by username or email, and the password compared with the hash. This takes the same time
   if there is no such user, so nobody can find out who has an account.
3. Blocked users are refused.
4. With [two-factor login](two-factor.md), they are asked for a code.
5. You call `issue_tokens` or `start_session`, which saves the login.

**A request arrives**
1. The middleware checks the token or cookie, and answers 401 if it is not valid.
2. Your handler gets the `CurrentUser`, and asks `user.require(EDIT_POSTS)?`, which answers 403 without it.

**A JWT client refreshes**
1. It sends the refresh token, and gets a new pair. The old refresh token stops working.
2. If an old one is used again, two people have it. That login ends for both.

**Someone changes or resets their password**
1. The new hash is saved, and all their logins end, so whoever knew the old password is out.
2. They get an email, in case it was not them.

## What is saved, and how

| | Saved as |
|---|---|
| Passwords, and codes sent by email | bcrypt hash |
| Cookies, links in emails, recovery codes | SHA-256 hash. They are random and long, so they cannot be guessed from it |
| What two-factor codes are made from | Encrypted, with a key that is not in the database |
| Usernames and emails | As they are, in lowercase |

So a copy of your database is not enough to log in. Short or common passwords can still be guessed from their
hash, which is why a longer `min_password_length` helps.

## Errors

Every function returns an `AuthError`. Use `?` in a handler, and the client gets the right status with
`{"message": "...", "code": "..."}`:

| Status | When |
|---|---|
| 400 | Something is not acceptable, such as a short password or an expired link |
| 401 | Not logged in, wrong name or password, or the login ended |
| 403 | Logged in, but not allowed. Also blocked users, an email that is not verified, and a wrong password or code when confirming something |
| 404 | No such team, user or provider |
| 409 | The username, email or provider is taken |
| 429 | Too many attempts. `Retry-After` says how many seconds to wait |
| 502 | Google or another provider did not answer as expected |
| 500 | A mistake in the setup, or the database failed. The client only sees "internal server error", and the reason goes to the log |
