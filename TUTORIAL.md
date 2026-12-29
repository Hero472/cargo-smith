# Tutorial: an API with login and role checks

You will create a project, add a feature with its own fields, and restrict a route.

You need Rust 1.88+, and MongoDB on port 27017:

```bash
docker run --rm -p 27017:27017 mongo:7
```

## 1. Create the project

```bash
cargo install cargo-smith
cargo-smith new my-api --auth
cd my-api
cargo-smith add feature products --fields name:string,price:f64
cargo run
```

In another terminal, check that it is up:

```bash
curl http://127.0.0.1:8080/health
# OK
```

`new --auth` also wrote a `.env` file with a random `JWT_SECRET`. Git ignores it. `HOST`, `PORT` and the database settings are configured there too.

## 2. Register and log in

```bash
curl -X POST http://127.0.0.1:8080/auth/register \
  -H "Content-Type: application/json" \
  -d '{"username": "ana", "email": "ana@example.com", "password": "correct horse"}'
```

New users get the `user` role. Before logging in, they have to verify their email. New projects
print emails in the server's terminal until you [set up a service](crates/smith-auth/docs/emails.md)
in `.env`. Copy the code from there:

```bash
curl -X POST http://127.0.0.1:8080/auth/verify-email \
  -H "Content-Type: application/json" \
  -d '{"email": "ana@example.com", "code": "123456", "password": "correct horse"}'
```

Log in with the username or the email:

```bash
curl -X POST http://127.0.0.1:8080/auth/login \
  -H "Content-Type: application/json" \
  -d '{"username": "ana", "password": "correct horse"}'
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

curl -X POST http://127.0.0.1:8080/products \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"name": "Pen", "price": 1.5}'

curl http://127.0.0.1:8080/products -H "Authorization: Bearer $TOKEN"
```

To get new tokens, post `{"refresh_token": "..."}` to `/auth/refresh`. Each refresh token works
once, so keep the new one. `POST /auth/logout` ends the login.

## 3. Add a field later

To add an optional note, edit `src/features/products/model.rs`. Add the first line to `Products`
and `CreateProducts`, and the others to `UpdateProducts`:

```rust
pub notes: Option<String>,

#[serde(default, deserialize_with = "cargo_smith::nullable")]
pub notes: Option<Option<String>>,
```

`nullable` tells `null`, which clears the note, apart from a request without one. Then copy the
field in `src/features/products/service.rs`:

```rust
// in `create`, inside `Products { ... }`
notes: data.notes,

// in `update`
if let Some(value) = data.notes {
    item.notes = value;
}
```

A new field that is not optional needs `#[serde(default)]` in `Products`. Otherwise products saved
before the change can no longer be read.

## 4. Restrict a route

Say who may delete products. In `src/features/auth/roles.rs`:

```rust
use cargo_smith::{Permission, Role};

pub const DELETE_PRODUCTS: Permission = Permission::new("delete_products");
pub const SELLER: Role = Role::new("seller").can(&[DELETE_PRODUCTS]);

pub const ROLES: &[Role] = &[SELLER];
```

And ask for that permission in `src/features/products/controller.rs`:

```rust
use cargo_smith::CurrentUser;

use crate::features::auth::roles::DELETE_PRODUCTS;

pub async fn delete(
    user: CurrentUser,
    repo: Repo,
    id: web::Path<String>,
) -> Result<impl Responder, AppError> {
    user.require(DELETE_PRODUCTS)?;
    // unchanged
}
```

Ana now gets a 403, because only sellers and admins can delete. Make her an admin, with a command that only
works on the server:

```bash
cargo run -- make-admin ana
```

After logging in again, she can.

`CurrentUser` also tells who is calling, with `user.id` and `user.username`. To let an admin make Ana
a seller, see [acting on other users](crates/smith-auth/docs/roles.md#acting-on-other-users).

## 5. Use a cookie instead

For a website, create the project with `--auth session`. The routes are the same, except that
there is no `/auth/refresh`: logging in sets a cookie, which the browser sends by itself.

## Troubleshooting

| Problem | Solution |
|---|---|
| `JWT_SECRET is not set` | Copy `.env.example` to `.env` and fill it in. Run from the project folder |
| The server stops after 30 seconds | MongoDB is not reachable at `DATABASE_URL` |
| 429 `too many attempts` | Wait for the seconds in the `Retry-After` header, or restart the server |
| 401 `... or the email is not verified yet` | Verify the email, or set `VERIFIED_EMAIL_REQUIRED=false` in `.env` |
| 401 `token expired` | Refresh the token or log in again |
| `no readable .cargo-smith file` | Run `add feature` from the project's root folder |

Next: [the library](DOCUMENTATION.md) for responses, validation and the database, and the
[guides about users and login](crates/smith-auth/README.md#guides).
