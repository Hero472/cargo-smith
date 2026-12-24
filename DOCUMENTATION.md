# Library documentation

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
| `Auth(AuthError)` | 401, 403 or 500 |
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

`update` sets the fields that are serialized, and leaves other stored fields untouched. For other
queries, `repository.collection()` returns the MongoDB driver's collection.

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

## Authentication

`AuthService` signs and verifies tokens. `AuthService::from_env()` reads `JWT_SECRET`, and
optionally `ENCRYPTION_KEY` for `encrypt` and `decrypt`. It fails if the secret is missing or
shorter than 32 bytes.

```rust
let tokens = auth.token_pair(&user.id, &user.username, &DefaultRoles::User)?;
let tokens = auth.refresh(&tokens.refresh_token)?;
```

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
  "data": { "username": "ana", "role": "admin" }
}
```

`generate_token` signs an access token with any other `data`.

### Role guards

Guards are handler parameters, and need `JwtMiddleware` on the route. They answer 403 when the
role does not match.

| Guard | Accepts |
|---|---|
| `RequireAuth` | Any valid token |
| `RequireAnyRole` | Any token with a role |
| `RequireAdmin`, `RequireUser`, `RequireGuest` | That role |
| `AuthGuard<AnyOf<(Admin, User)>>` | Any of the listed roles |

Import `GuardClaims` for `guard.user_id()`, `guard.username()` and `guard.has_role(...)`.

### Custom roles

```rust
use cargo_smith::{create_auth_aliases, define_custom_roles};

define_custom_roles! {
    AppRoles {
        Editor => EditorRole,
        Viewer => ViewerRole,
    }
}

create_auth_aliases! { EditorRole => RequireEditor }
```

This defines the enum `AppRoles`, which you pass to `token_pair`, and the guard `RequireEditor`.
Role names in tokens are the lowercase variant names, such as `editor`.

## Request logging

`ApiInterceptor` logs each request through [`tracing`](https://docs.rs/tracing) and adds an
`x-response-time-ms` header. Generated projects set up `tracing_subscriber` to print the logs.

## Configuration

`Config::init()` loads `.env`. `Config::get(key)` panics if a variable is missing, and
`Config::get_or(key, default)` does not.
