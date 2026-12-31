# The cargo-smith library

Responses, errors, validation and MongoDB for Actix Web apps.

- [Responses](#responses), [errors](#errors) and [validation](#validation)
- [Database](#database), [items that belong to someone](#items-that-belong-to-someone) and
  [pagination](#pagination)
- [Users and login](#users-and-login)
- [Request logging](#request-logging) and [configuration](#configuration)

Generated projects already depend on this library. To use it in another Actix Web app, turn off
the CLI:

```toml
cargo-smith = { version = "0.5", default-features = false }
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
| `Auth(AuthError)` | See [its errors](crates/smith-auth/docs/how-it-works.md#errors) |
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
- Take the ID from `user.id` or from [your data in the token](crates/smith-auth/docs/tokens-and-sessions.md#your-own-data-in-the-token), never from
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

## Users and login

`cargo-smith` re-exports [`smith-auth`](crates/smith-auth), which has its own
[guides](crates/smith-auth/README.md#guides). Start with
[how it works](crates/smith-auth/docs/how-it-works.md). In their examples, write `cargo_smith` instead of
`smith_auth`: you do not need to add `smith-auth` to your project. Its features work here too:

```toml
cargo-smith = { version = "0.5", default-features = false, features = ["oauth"] }
```

| Feature | Adds |
|---|---|
| `oauth` | Logins with Google, GitHub and Discord |
| `postgres`, `sqlite`, `turso` | `SqlStore`, to keep users in that database instead of MongoDB |
| `smtp`, `microsoft` | [Sending emails](crates/smith-auth/docs/emails.md) with Google or others, or with Microsoft 365 |

This library adds the MongoDB stores:

```rust
let accounts = Accounts::builder(MongoUsers::new(&db).await?, MongoSessions::new(&db).await?)
    .with_email(MongoVerifications::new(&db).await?, my_mailer)    // optional
    .with_teams(MongoTeams::new(&db).await?, &[EDITOR, DESIGNER]) // optional
    .build()?;
```

For [two-factor login](crates/smith-auth/docs/two-factor.md), pass a `MongoTwoFactor` to `with_two_factor`.
For [logins with Google and others](crates/smith-auth/docs/providers.md), pass a `MongoIdentities` to
`with_providers`. All of them create their own collections, which start with `auth_`.

### In a generated project

`new --auth` sets all of this up. Your part is in `src/features/auth/`:

| File | What to change there |
|---|---|
| `roles.rs` | [Your roles and permissions](crates/smith-auth/docs/roles.md) |
| `emails.rs` | [The look and the texts of all emails](crates/smith-auth/docs/emails.md), and your own |
| `service.rs` | [Settings](crates/smith-auth/docs/accounts.md#settings), and more features with `with_...` |

To send an email from a handler, take `mailer: web::Data<AppMailer>`. Emails are only printed until you [set up a service](crates/smith-auth/docs/emails.md) in `.env`,
with `SMTP_...` or `MICROSOFT_...`. If a setting is missing, the app does not start and says which.

It has these routes:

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

Login, verified emails and permissions work as described in the guides, with two differences: emails must be
verified before the first login (`VERIFIED_EMAIL_REQUIRED`), and the settings come from `.env`, where each has
a comment.

For the first admin, register and then run `cargo run -- make-admin ana` on the server.

There are no routes yet for teams, Google, two-factor login or managing users. Write your own with the
[guides](crates/smith-auth/README.md#guides).

## Request logging

`ApiInterceptor` logs each request through [`tracing`](https://docs.rs/tracing) and adds an
`x-response-time-ms` header. Generated projects set up `tracing_subscriber` to print the logs.

## Configuration

`Config::init()` loads `.env`. `Config::get(key)` panics if a variable is missing, and
`Config::get_or(key, default)` does not.
