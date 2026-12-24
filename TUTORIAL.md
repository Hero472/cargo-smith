# Tutorial: an API with login and role checks

You will create a project, add a feature with its own fields, and restrict a route to admins.

You need Rust 1.88+, and MongoDB on port 27017:

```bash
docker run --rm -p 27017:27017 mongo:7
```

## 1. Create the project

```bash
cargo install cargo-smith
cargo-smith new my-api --auth
cd my-api
cargo-smith add feature users
cargo run
```

In another terminal, check that it is up:

```bash
curl http://127.0.0.1:8080/health
# OK
```

`new --auth` also wrote a `.env` file with a random `JWT_SECRET` and a development login.
Git ignores it. `HOST`, `PORT` and the database settings are configured there too.

## 2. Log in

Copy `DEV_PASSWORD` from `.env`:

```bash
curl -X POST http://127.0.0.1:8080/auth/login \
  -H "Content-Type: application/json" \
  -d '{"username": "admin", "password": "<DEV_PASSWORD>"}'
```

```json
{
  "message": "login successful",
  "data": { "access_token": "eyJ...", "refresh_token": "eyJ..." }
}
```

Every feature requires the access token, which lasts 15 minutes:

```bash
TOKEN="eyJ..."

curl -X POST http://127.0.0.1:8080/users \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"name": "Ana"}'

curl http://127.0.0.1:8080/users -H "Authorization: Bearer $TOKEN"
```

To get new tokens, post `{"refresh_token": "..."}` to `/auth/refresh`.

## 3. Add a field

Features start with one example field, `name`. To add an email, edit
`src/features/users/model.rs`:

```rust
pub struct Users {
    #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub email: String,
}

pub struct CreateUsers {
    #[validate(length(min = 1))]
    pub name: String,
    #[validate(email)]
    pub email: String,
}

pub struct UpdateUsers {
    #[validate(length(min = 1))]
    pub name: Option<String>,
    #[validate(email)]
    pub email: Option<String>,
}
```

Then copy it in `src/features/users/service.rs`:

```rust
// in `create`
let item = Users {
    id: None,
    name: data.name,
    email: data.email,
};

// in `update`
if let Some(email) = data.email {
    item.email = email;
}
```

Users saved before this change have no email and can no longer be read. Delete them, or put
`#[serde(default)]` on the new field.

## 4. Restrict a route by role

Take a guard as a handler parameter. In `src/features/users/controller.rs`:

```rust
use cargo_smith::RequireAdmin;

pub async fn delete(
    _guard: RequireAdmin,
    repo: Repo,
    id: web::Path<String>,
) -> Result<impl Responder, AppError> {
    // unchanged
}
```

Other roles now get a 403. To read who is calling, name the guard and import `GuardClaims`:

```rust
use cargo_smith::{GuardClaims, RequireAuth};

pub async fn me(guard: RequireAuth) -> impl Responder {
    ApiResponse::ok("me", guard.username().to_string())
}
```

## 5. Use real accounts

`src/features/auth/service.rs` accepts only the development login. Replace the body of
`find_account` with a lookup in your database, comparing passwords with
`AuthService::verify_password`. When creating users, store
`AuthService::hash_password(password)?` and never the password itself.

## Troubleshooting

| Problem | Solution |
|---|---|
| `JWT_SECRET is not set` | Copy `.env.example` to `.env` and fill it in. Run from the project folder |
| Requests hang, then return 500 | MongoDB is not reachable at `DATABASE_URL` |
| 401 `token expired` | Refresh the token or log in again |
| `no readable .cargo-smith file` | Run `add feature` from the project's root folder |

The [documentation](DOCUMENTATION.md) covers the rest of the library.
