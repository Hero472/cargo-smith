# Library documentation

Generated projects already depend on this library. To use it in another Actix Web app, turn off
the CLI:

```toml
cargo-smith = { version = "0.6", default-features = false }
```

If you only need authentication, depend on [`smith-auth`](crates/smith-auth) instead.

## Responses

`ApiResponse` sets the HTTP status and serializes as `{"message": ..., "data": ...}`. `data` is
left out when there is none.

```rust
use cargo_smith::ApiResponse;

ApiResponse::ok("user retrieved", user)       // 200
ApiResponse::created("user created", user)    // 201
ApiResponse::<()>::success("done")            // 200, no data
ApiResponse::<()>::no_content()               // 204, no body
ApiResponse::<()>::not_found("no such user")  // 404
```

There are also constructors for the other common status codes, and `err(status, message)`.

## Errors

Return `AppError` from handlers and use `?`:

```rust
async fn get_user(repo: Repo, id: web::Path<String>) -> Result<impl Responder, AppError> {
    let user = repo
        .find_by_id(&id)
        .await?
        .ok_or_else(|| AppError::NotFound("no such user".into()))?;
    Ok(ApiResponse::ok("user retrieved", user))
}
```

| Variant | Status |
|---|---|
| `BadRequest` | 400 |
| `Unauthorized` | 401 |
| `Forbidden` | 403 |
| `NotFound` | 404 |
| `Internal` | 500 |
| `Auth(AuthError)` | 400, 401, 403, 409, 429 or 500 |
| `Database(DbError)` | 400 for an invalid ID, 404 for not found, otherwise 500 |

Clients see only `internal server error` for a 500. The details go to the log.

## Validation

`ValidatedJson<T>` parses a JSON body and runs its [`validator`](https://docs.rs/validator)
rules, answering 400 if either fails.

```rust
#[derive(Deserialize, Validate)]
pub struct CreateUser {
    #[validate(length(min = 1))]
    pub name: String,
}

async fn create(body: ValidatedJson<CreateUser>) -> impl Responder {
    let user = body.into_inner();
    // ...
}
```

## Database

`Db` holds the connection pool, and `db.collection::<T>("name")` returns a `MongoRepository<T>`.
It implements `Repository<T>`: `find_all`, `find_by_id`, `create`, `update`, `delete` and
`find_paginated`. Implement that trait to support another database.

Models use string IDs. MongoDB stores them as native `ObjectId`s:

```rust
#[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
pub id: Option<String>,
```

Generated update requests keep fields that were not sent. For optional fields, `null` clears the value.

`update` sets the fields that are serialized, and leaves other stored fields untouched. For other
queries, `repository.collection()` returns the MongoDB driver's collection.

### Items that belong to someone

`owned_by` names the field with the owner, such as a user or a company:

```rust
let invoices = db.collection::<Invoice>("invoices").owned_by("company_id");

invoices.find_all().await?;                    // does not compile
invoices.of(&company_id).find_all().await?;    // only the invoices of this company
invoices.all_owners().find_all().await?;       // everything, for example for admins
```

- `of(...)` has everything `Repository` has. Items of other owners seem not to exist, so asking for
  one should end in a 404.
- New items get that owner whatever they contain, and `update` cannot change it.
- Take the ID from `user.id` or from [your data in the token](#your-own-data-in-tokens), never from
  the request. `of(...)` cannot tell where it came from.
- Queries through `all_owners()`, including the driver's `collection()`, are not limited.
- The field holds the ID as a string. With many items, create an index on it.

`crates/cargo-smith/examples/invoices.rs` is a complete example, with the company in the token.

### Pagination

```rust
use cargo_smith::{PaginationQuery, QueryFields, Repository};

async fn list(repo: Repo, query: web::Query<PaginationQuery>) -> Result<impl Responder, AppError> {
    let fields = QueryFields {
        search: &["name"],
        filter: &["status"],
        sort: &["name", "created_at"],
    };
    let page = repo.find_paginated(&query, fields).await?;
    Ok(ApiResponse::ok("users retrieved", page))
}
```

| Parameter | Meaning |
|---|---|
| `page` | Page number, from 1 |
| `limit` | Items per page, 10 by default and at most 100 |
| `q` | Text to find in the `search` fields, ignoring case |
| `sort_by`, `sort_order` | A `sort` field, and `asc` or `desc` (default) |
| anything else | Filters by equality, if it is a `filter` field |

Clients control these parameters, so fields you did not list are ignored. The response holds
`items` and `meta` (`total`, `page`, `limit`, `total_pages`, `has_next`).

## Accounts

`Accounts` registers users and logs them in. It needs a place to keep users and logins:

```rust
let accounts = Accounts::new(MongoUsers::new(&db).await?, MongoSessions::new(&db).await?);

let registration = Registration {
    username: Some("ana".into()),
    email: Some("ana@example.com".into()),
    password: "correct horse".into(),
};
accounts.register(registration, client_ip(&req, false)).await?; // always `Role::USER`
let login = accounts.login("ana", "correct horse", client_ip(&req, false)).await?;
let user = login.into_user()?; // or see "Two-factor login" below
accounts.change_password(&user.id, "correct horse", "battery staple").await?;
accounts.logout_everywhere(&user.id).await?;

let system = accounts.as_system(); // checks nothing, see below
system.block(&user.id, None, Some("spam")).await?; // or Some(date) instead of None
system.unblock(&user.id).await?;
system.delete_user(&user.id).await?;
```

- MongoDB keeps them in `auth_users` and `auth_sessions`. For another database, implement
  `UserStore` and `SessionStore` from `smith_auth`.
- Usernames and emails are unique and ignore case. Users can log in with either. To do
  without usernames, see [below](#users-without-a-username). Usernames are 3 to
  64 ASCII letters, digits or `. _ - +`. Passwords have at least 8 characters and at most 72 bytes.
- Do not trust an email until `email_verified_at` is set. See [email verification](#email-verification).
- `as_system()` is for the app itself. When someone asks for an action on another user, use
  [`acting_as`](#acting-on-other-users).
- Blocking or deleting a user ends their logins. A JWT access token still works until it expires.
- `as_system().create_user` also takes a role. `create_first_admin` creates a super admin if there is none.
  Generated projects call it with `ADMIN_USERNAME`, `ADMIN_EMAIL` and `ADMIN_PASSWORD`. See
  [roles](#roles-and-permissions).
- Changing a password ends all logins of that user.
- After 10 failed logins for an account from one IP address, or 50 for any accounts, `login` answers
  429 to that address until 15 minutes have passed since the first. Pass the address, or strangers
  can lock users out by failing on purpose.
- After 100 failures for an account from all addresses together, only addresses where the user
  logged in during the last 30 days can still try. Resetting the password lifts this.
- One IP address can also register, ask for emails and try
  codes 30 times in 15 minutes. Change this and other settings with `Accounts::with_config`.
  Counts and known addresses are kept in memory, per server process.

Generated projects have these routes:

| Route | Body | |
|---|---|---|
| `POST /auth/register` | `username`, `email`, `password` | Public |
| `POST /auth/login` | `username` or `email`, `password` | Public |
| `POST /auth/refresh` | `refresh_token` | Public, JWT only |
| `POST /auth/verify-email` | `password` and `token`, or `password`, `email` and `code` | Public |
| `POST /auth/verify-email/resend` | `email` | Public |
| `POST /auth/forgot-password` | `email` | Public |
| `POST /auth/reset-password` | `token`, `new_password` | Public |
| `GET /auth/me` | | |
| `PUT /auth/password` | `current_password`, `new_password` | |
| `POST /auth/logout` | | Ends this login |
| `POST /auth/logout-all` | | Ends all logins |

### Users without a username

With `username_required: false` in `AccountsConfig`, or `USERNAME_REQUIRED=false` in a generated
project, users can register with only an email. `email_required: false` does the opposite. Everyone
needs at least one of them. `user.username` is an `Option` for this reason.

`accounts.change_username(&user.id, Some("ana"))` sets a username later, and `None` removes it. The old
one is free for others at once, so refer to users by their ID.

## Email verification

```rust
let accounts = accounts.with_email(MongoVerifications::new(&db).await?, my_mailer);

accounts.register(registration, ip).await?;             // sends the first message
accounts.resend_verification("ana@example.com", ip).await?;
accounts.verify_email(&token, password, ip).await?;     // from the link, or
accounts.verify_email_code("ana@example.com", "123456", password, ip).await?;
```

`my_mailer` implements `Mailer`, which receives the address, the link's token and the code, and sends
them however you like. Generated projects have a `ConsoleMailer` in `src/features/auth/mailer.rs`
that only prints them. Replace it before going to production.

- The link works for 24 hours and the code for 10 minutes. Both work once. Only the last
  code works, and five wrong ones cancel it. Links are not affected by either.
- An address gets at most one message a minute and five a day.
- Link to a page that asks for the password and posts it with the token. Without the password,
  someone could register with the email of another person, wait for them to confirm it, and share
  the account with them. A wrong password does not use up the link.
- With `verified_email_required` in `AccountsConfig`, users cannot log in before verifying. It is off
  by default, but on in generated projects (`VERIFIED_EMAIL_REQUIRED`).

### Forgotten passwords

```rust
accounts.request_password_reset("ana@example.com", ip).await?;
accounts.reset_password(&token, "battery staple").await?;
```

- The link works once, for an hour. An address gets at most one a minute and three an hour.
- Link to a page that asks for a new password and posts it with the token.
- A reset ends all logins, lifts the limit on failed logins, and verifies the email. If someone else
  registered with an email, its owner recovers it this way.
- Users get an email whenever their password changes, and links sent before stop working.
- There is no code to type in. Trying a few codes on many accounts would eventually open one.

### Hiding who has an account

With `verified_email_required`, strangers cannot ask whether an email has an account:

- `register` returns `None` for a taken email instead of an error, and tells its owner by email.
  Answer the same as for a new user.
- `login` does not say whether the account, the password or the verification is the problem.
- Emails are sent after answering, and passwords and codes are always checked against some hash, so
  the time to answer does not tell either.

Without it, new users can log in at once, so `register` has to report a taken email. Usernames are
public: `register` always reports a taken one.

## Google, GitHub and Discord

Users can log in with an account from another provider. Turn on the feature:

```toml
smith-auth = { version = "0.6.0", features = ["oauth"] }
```

Create a client ID and secret at [Google](https://console.cloud.google.com/apis/credentials),
[GitHub](https://github.com/settings/developers) or
[Discord](https://discord.com/developers/applications), with the exact return address:

```rust
let google = Google::new(&id, &secret, "https://api.example.com/auth/google/callback")?;
let github = GitHub::new(&id, &secret, "https://api.example.com/auth/github/callback")?;
let accounts = accounts.with_providers(
    MemoryIdentities::default(), // or your own `IdentityStore`
    vec![Box::new(google), Box::new(github)],
)?;
```

`MemoryIdentities` forgets everything on restart. There is no version for a database yet, so
implement `IdentityStore` before using this in production.

Two handlers are enough for all providers:

```rust
// GET /auth/{provider}
let provider = accounts.find_provider(&name)?; // `ProviderKind::Google`, or answer 404
let start = accounts.start_provider_login(provider, client_ip(&req, false)).await?;
// redirect to `start.url`, with `start.cookie`

// GET /auth/{provider}/callback, with `answer: web::Query<ProviderAnswer>`
let login = accounts.finish_provider_login(provider, &answer, &req).await?;
// then `issue_tokens` or `start_session` with `login.login.into_user()?`, as after `login`.
// With two-factor login, match on `login.login` instead.
```

`crates/smith-auth/examples/social_login.rs` is a complete app.

- New users have no password and no username. `login.outcome` is `Registered` for them, so you can ask
  for a username and call `change_username`.
- **An account with the same email is never joined automatically**, or whoever registered with the
  email of someone else could share their account. The answer is 409: log in and connect the provider.
- An email counts only if the provider has verified it. Users are recognized by their ID, so they
  can change their email.
- Each login works once, for 10 minutes, in the browser that started it. PKCE is always used, and the
  tokens of the provider are not stored.

With JWTs, do not put your tokens in an address when redirecting back to a frontend. Instead, register a
page of the frontend as the return address. It posts the `code` and `state` to your API, with
`credentials: "include"`, and gets the tokens as the answer. The API and the frontend must share a
domain, as for [sessions](#sessions).

### Connecting and disconnecting

```rust
// Redirect as above. The same callback finishes it, with the outcome `Connected`.
let start = accounts.start_connecting(ProviderKind::Google, &user, password).await?;

accounts.connected_providers(&user.id).await?; // [Google]
accounts.disconnect_provider(ProviderKind::Google, &user, password).await?;
```

- Both ask for the password again. Users without one must have logged in within the last 10 minutes.
- The user gets the message `ProviderConnected`, in case it was someone else.
- Resetting a password disconnects all providers. Changing it does not.
- The only way to log in cannot be removed. Users can set a password first, with a password reset.

For another provider, implement `Provider`. The documentation of `OAuthClient` has GitLab as an example.

## Two-factor login

A stolen password is not enough for users who protect their account with an app such as Google
Authenticator, Authy or 1Password. Set it up once:

```rust
// `key` has at least 32 bytes, from `generate_secret`. Keep it with your other secrets.
let accounts = accounts.with_two_factor(MemoryTwoFactor::default(), "My App", &key)?;
```

`MemoryTwoFactor` forgets everything on restart, which **turns it off for everyone**. There is no version
for a database yet, so implement `TwoFactorStore` before using this in production.

Users turn it on themselves:

```rust
// 1. Show this address as a QR code. Draw it yourself: it is secret.
let url = accounts.start_two_factor(&user, password).await?;
// 2. It is on once they type the first code. Show the 10 recovery codes, only now.
let recovery_codes = accounts.confirm_two_factor(&user, &code).await?;
```

From then on, their login has a second step:

```rust
match accounts.login(&name, &password, ip).await? {
    Login::Done(user) => { /* `issue_tokens` or `start_session` */ }
    Login::CodeNeeded(token) => { /* send the token, and ask for the code */ }
}
// Another route, with the token and what the user typed
let user = accounts.finish_login(&token, &code, ip).await?; // then as for `Done`
```

- `finish_login` answers 403 for a wrong code, to try again with the same token, and 401 if they have to
  log in again. The token works for 5 minutes, once, and for nothing else.
- Each code works once. After 5 wrong ones, the user has to wait until 15 minutes have passed since the
  first. Only someone who knows the password can use them up. They are counted in memory, per server
  process.
- Logins with a [provider](#google-github-and-discord) need the code too.
- **Lost phone:** a recovery code works instead, once each.
- **Forgotten password:** a reset does not skip the code, or access to the email would be enough.
- **Lost everything:** an admin turns it off with `accounts.acting_as(&admin).disable_two_factor(&id)`,
  after making sure who is asking. It ends all logins of the user. It needs the permission
  `DISABLE_TWO_FACTOR`, and nobody can do it for themselves.
- `disable_two_factor(&user, password, &code)` turns it off, with both the password and a code.
  `has_two_factor` tells whether it is on.
- The user gets the message `TwoFactorEnabled` or `TwoFactorDisabled`, in case it was someone else.
- What the codes are made from is stored encrypted. If the key changes, only recovery codes work.

`login(...).await?.into_user()?` is for apps without it, as in generated projects. It answers 403 if a
code is needed, so nobody gets in without one.

To try it with your own phone, run `cargo run -p smith-auth --example two_factor`.

## Sessions

`accounts.start_session(&user, ttl)` returns a random token for a cookie, which
`SessionConfig::cookie` builds. The database only stores its hash. `SessionMiddleware` answers 401
unless the request has a valid cookie, and reads the session and user on every request.

Browsers also send cookies with requests made by other websites. `CrossOriginProtection` rejects
those with 403, so wrap the whole app in it. Generated projects do, and accept the sites listed in
`ALLOWED_ORIGINS`. `GET` requests are not checked, so they must never change data.

A frontend on another origin has to send credentials, for example
`fetch(url, { credentials: "include" })`. It must share the API's domain (`app.example.com` and
`api.example.com`), because the cookie is `SameSite=Lax`.

## Tokens

`AuthService` signs and verifies tokens. `AuthService::from_env()` reads `JWT_SECRET`, and
optionally `JWT_ISSUER`, `JWT_AUDIENCE`, and `ENCRYPTION_KEY` for `encrypt` and `decrypt`. It fails if the secret is missing or
shorter than 32 bytes.

```rust
let tokens = accounts.issue_tokens(&auth, &user).await?;
let tokens = accounts.refresh_tokens(&auth, &tokens.refresh_token).await?;
```

Access tokens last 15 minutes and refresh tokens 7 days. Each refresh token works once: if one is
used again, it may have been stolen, and that login ends. Clients must store the new refresh token.
If the reply got lost, they can retry with the previous one for 30 seconds. Logging out stops refreshing, while an access token
already issued works until it expires.

Without a user store, `auth.stateless_token_pair(...)` and `auth.refresh_stateless(...)` issue stateless tokens. Those cannot be revoked.

`JwtMiddleware` answers 401 unless the request has a valid access token in
`Authorization: Bearer <token>`. WebSocket upgrades may use `?token=` instead. Wrap the scope to
protect, not the whole app, so login stays reachable:

```rust
web::scope("/api").wrap(JwtMiddleware::new(auth.clone()))
```

### Token contents

```json
{
  "sub": "user-id",
  "iat": 1700000000,
  "exp": 1700000900,
  "token_type": "access",
  "iss": "my_api",
  "aud": "my_api",
  "data": { "username": "ana", "role": "editor", "permissions": ["edit_posts"] }
}
```

`generate_token` signs an access token with any other `data`.

`iss` is who created the token, and `aud` which app it is for. Set them with `JWT_ISSUER` and
`JWT_AUDIENCE`, or `with_issuer` and `with_audience`. Tokens with other values, or without them, are
rejected. Generated projects use the name of the project. Changing them logs everyone out.

### Your own data in tokens

Implement `TokenData` to add a few things that most requests need, so handlers do not have to ask
the database:

```rust
#[derive(Serialize, Deserialize)]
struct MyData {
    company_id: String,
}

#[async_trait]
impl TokenData for Companies {
    type Data = MyData;

    async fn load(&self, user: &UserRecord) -> Result<MyData, AuthError> {
        let member = self.members.find_by_id(&user.id).await?;
        let member = member.ok_or(AuthError::Forbidden("no company yet".into()))?;
        Ok(MyData { company_id: member.company_id })
    }
}

let accounts = accounts.with_token_data(companies);

async fn invoices(user: CurrentUser) -> Result<impl Responder, AppError> {
    let my: MyData = user.read_data()?;
    // ...
}
```

- `load` runs at login and at each refresh. The data can be as old as the access token, 15 minutes by
  default. After changing it, let the client call `/auth/refresh`. Ask the database for anything that
  must be exact.
- An error from `load` ends the login or the refresh. Return a default if users may lack the data.
- Clients can read it but not change it. Keep it small, because it is sent with every request.
- It is in `data.app` of the access token, apart from the username, role and permissions.
- If it does not fit your type, for example after adding a field, `read_data` answers 401 and the
  client gets a current token by refreshing.
- With cookie sessions, `load` runs on every request, so the data is always current.
- Stateless tokens from `stateless_token_pair` do not have it.

### Roles and permissions

Every user has one role. A role has permissions, and handlers ask for a permission. Changing what
editors can do then means changing one list, and no handlers.

| Role | |
|---|---|
| `Role::SUPER_ADMIN` | Can do everything. The last one cannot be removed or blocked |
| `Role::ADMIN` | Can do everything, except to admins and super admins |
| Your own roles | What you allow |
| `Role::USER` | Every new account. No permissions |

Define your own as constants. Generated projects have `src/features/auth/roles.rs` for them:

```rust
const EDIT_POSTS: Permission = Permission::new("edit_posts");
const DEPLOY: Permission = Permission::new("deploy");

const EDITOR: Role = Role::new("editor").can(&[EDIT_POSTS, Permission::BLOCK_USERS]);
const DEVELOPER: Role = Role::new("developer").can(&[DEPLOY]);

let accounts = accounts.with_roles(&[EDITOR, DEVELOPER]); // once, at startup
```

In a handler, take the `CurrentUser`. It answers 401 without a login, and `require` answers 403:

```rust
async fn edit_post(user: CurrentUser) -> Result<impl Responder, AppError> {
    user.require(EDIT_POSTS)?;
    // user.id, user.username, user.role, user.can(DEPLOY)
}
```

For a whole section, so that no handler can forget it. The login goes last:

```rust
web::scope("/admin")
    .wrap(RequirePermission::new(Permission::VIEW_USERS))
    .wrap(JwtMiddleware::new(auth.clone()))
```

- Admins have every permission. One that you give to no role is only for them.
- The database and tokens hold the names of roles and permissions, so do not rename one in use.
- With JWTs, a changed role or permission applies from the next refresh, after 15 minutes at most.
  With cookie sessions it applies at once.
- Where 15 minutes is too long, such as for payments, use
  `accounts.require_now(&user, REFUND).await?`. It asks the database, and also stops users who were
  blocked or logged out in the meantime.
- `/auth/me` answers with the `permissions` too, so a frontend knows which buttons to show. The list
  is empty for admins.

### Acting on other users

`acting_as` lets some users block, delete, create or promote others:

```rust
let editor = accounts.acting_as(&user);
editor.block(&other_id, None, Some("spam")).await?;
editor.change_role(&other_id, accounts.find_role(&body.role)?).await?;
```

1. They need the permission: `BLOCK_USERS`, `DELETE_USERS`, `CREATE_USERS`, `CHANGE_ROLES` or
   `DISABLE_TWO_FACTOR`.
2. They need power over the other user. Your own roles have it over `USER` only, so an editor cannot
   block a developer or another editor.
3. Nobody can give a role with permissions that they lack.

To put a role above others, name them:

```rust
const TEAM_LEAD: Role = Role::new("team_lead")
    .can(&[EDIT_POSTS, DEPLOY, Permission::BLOCK_USERS, Permission::CHANGE_ROLES])
    .manages(&[EDITOR, DEVELOPER]);
```

Their login and role are checked in the database each time, so the token of someone who was demoted,
blocked or logged out has no power.

`accounts.as_system()` has the same functions **without any check** of who asks. It is for what the
app does by itself, such as a scheduled job, and for users who delete their own account. Never use it
because someone asked for something about another user.

`VIEW_USERS` is for your own pages. Nothing in the crate checks it.

### Teams

A user can have another role in each team, such as leader in one and editor in the next. These roles
are apart from the ones of the app. Define all that any team can use, and set them up once:

```rust
const EDITOR: Role = Role::new("editor").can(&[EDIT_POSTS]);
const DESIGNER: Role = Role::new("designer").can(&[EDIT_IMAGES]);

let accounts = accounts.with_teams(MongoTeams::new(&db).await?, &[EDITOR, DESIGNER]);
```

Each team chooses which of them it uses, and always has a `Role::LEADER`:

```rust
let teams = accounts.teams();
let blog = teams.create("Blog", &[EDITOR], &user.id).await?; // the user becomes the leader
let shop = teams.create("Shop", &[EDITOR, DESIGNER], &user.id).await?;
```

In a handler, ask for the member. It answers 404 to anyone else, whether the team exists or not:

```rust
let member = accounts.teams().member(&team_id, &user).await?;
member.require(EDIT_POSTS)?; // or answer 403
let posts = posts.of(&member.team_id); // an `OwnedRepository`: only the posts of this team
```

`user.require` asks for the role in the app, and `member.require` for the one in the team.

`in_team` changes a team, if the user may:

```rust
let team = accounts.acting_as(&user).in_team(&team_id);
team.add(&other_id, EDITOR).await?;
team.change_role(&other_id, accounts.teams().find_role(&body.role)?).await?;
team.remove(&other_id).await?;
```

| | Can |
|---|---|
| `Role::LEADER` | Do everything, except remove or demote other leaders |
| Your own roles | Add, change and remove members with `MANAGE_MEMBERS`, for the roles they `manages`. Change the name and roles of the team with `EDIT_TEAM` |
| Administrators of the app, and roles with `MANAGE_TEAMS` | All of that in every team, and list them with `teams.all`, but not see the data |

- Administrators who need to see the data add themselves, and then appear among the members. With
  `admins_enter_teams: true` in `AccountsConfig`, they are leaders of every team instead.
- The last leader cannot leave or step down before naming another. Deleting their account does
  work, and then an administrator has to name one.
- `member` asks the database each time, so whoever was removed is out at once.
- `teams.create` and `teams.find` do not check who asks. Decide in your handler who may create teams.
- `add` does not ask the new member. For invitations, store them yourself, and call
  `accounts.as_system().add_to_team(...)` when they accept.
- Deleting a team does not delete your own data about it.

## Request logging

`ApiInterceptor` logs each request through [`tracing`](https://docs.rs/tracing) and adds an
`x-response-time-ms` header. Generated projects set up `tracing_subscriber` to print the logs.

## Configuration

`Config::init()` loads `.env`. `Config::get(key)` panics if a variable is missing, and
`Config::get_or(key, default)` does not.
