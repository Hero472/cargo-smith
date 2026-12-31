# Your database

| Database | Use | Where |
|---|---|---|
| PostgreSQL | `SqlStore::postgres(pool)` | Feature `postgres` |
| SQLite | `SqlStore::sqlite(pool)` | Feature `sqlite` |
| Turso, or a libSQL server | `SqlStore::turso(url, token)` | Feature `turso` |
| MongoDB | `MongoUsers`, `MongoSessions`, `MongoVerifications`, `MongoTeams`, `MongoIdentities`, `MongoTwoFactor` | [`cargo-smith`](https://crates.io/crates/cargo-smith) |
| None, for tests | `MemoryUsers`, `MemorySessions` and so on. **They forget everything when the app stops** | Always there |
| Another one | [Write your own](#writing-your-own) | |

## PostgreSQL, SQLite and Turso

```bash
cargo add smith-auth --features sqlite
```

One `SqlStore` keeps everything, so give a clone of it to each feature that you use:

```rust
use smith_auth::sqlx::SqlitePool;
use smith_auth::{Accounts, Mailer, Role, SqlStore};

const EDITOR: Role = Role::new("editor");

async fn accounts(mailer: impl Mailer) -> Result<Accounts, Box<dyn std::error::Error>> {
    let pool = SqlitePool::connect("sqlite://app.db?mode=rwc").await?;
    let store = SqlStore::sqlite(pool).await?;

    Ok(Accounts::builder(store.clone(), store.clone())
        .with_email(store.clone(), mailer)
        .with_teams(store, &[EDITOR])
        .build()?)
}
```

With the others, only the store changes:

```rust
use smith_auth::{SqlStore, StoreError, sqlx::PgPool};

async fn postgres(pool: PgPool) -> Result<SqlStore, StoreError> {
    SqlStore::postgres(pool).await
}

/// From `turso db show my-app --url` and `turso db tokens create my-app`.
async fn turso(token: &str) -> Result<SqlStore, StoreError> {
    SqlStore::turso("libsql://my-app-ana.turso.io", token).await
}
```

The token of Turso opens the whole database. Keep it in the environment, not in the code.

## In a project that you already have

`smith-auth` does not need a project made with `cargo-smith`. Pass the `sqlx` pool that your app already has. If it
is of another version, use the one in `smith_auth::sqlx`.

`SqlStore` creates its own tables the first time, with names that start with `auth_`. It never touches yours. Point
to its users from your tables with a text column:

```sql
CREATE TABLE posts (
    id TEXT PRIMARY KEY,
    author_id TEXT NOT NULL, -- the `id` of auth_users, which is `user.id` in a handler
    title TEXT NOT NULL
);
```

After deleting a user, delete their rows in your tables too.

**You already have a table with users?** Then either:

- Copy them once into `auth_users`. Their passwords keep working if they are bcrypt hashes. Store times as
  milliseconds since 1970, and usernames and emails in lowercase.
- Or keep your table, and [write a `UserStore`](#writing-your-own) for it. That is one trait with seven functions.
  Everything else can still use `SqlStore`.

## Writing your own

What `smith-auth` needs from a database is in traits called stores. You only need the ones for what you use:

| Store | For |
|---|---|
| `UserStore`, `SessionStore` | Always |
| `VerificationStore` | `with_email` |
| `TeamStore` | `with_teams` |
| `IdentityStore` | `with_providers` |
| `TwoFactorStore` | `with_two_factor` |

Each is a list of small functions, such as "find a user by email". Start from the memory version, which is short:
[`src/stores/memory.rs`](../src/stores/memory.rs). For SQL, see [`src/stores/sql`](../src/stores/sql).

```rust
use smith_auth::{Session, SessionStore, StoreError, async_trait};
use std::time::SystemTime;

struct MySessions; // with your connection inside

#[async_trait]
impl SessionStore for MySessions {
    async fn create(&self, session: Session) -> Result<(), StoreError> {
        todo!("INSERT INTO sessions ... {}", session.id)
    }

    async fn find(&self, id: &str) -> Result<Option<Session>, StoreError> {
        todo!("SELECT * FROM sessions WHERE id = {id}")
    }

    /// One query, so that only one of two requests at the same moment succeeds:
    ///
    /// UPDATE sessions
    /// SET refresh_id = $to, previous_refresh_id = $from, rotated_at = now(), expires_at = $expires_at
    /// WHERE id = $id AND refresh_id = $from AND expires_at > now()
    async fn rotate(
        &self,
        id: &str,
        from: &str,
        to: &str,
        expires_at: SystemTime,
    ) -> Result<bool, StoreError> {
        todo!("return whether a row changed: {id} {from} {to} {expires_at:?}")
    }

    /// For cookie logins that go on while they are used. Without it they end after their time:
    ///
    /// UPDATE sessions SET expires_at = $expires_at WHERE id = $id AND expires_at > now()
    async fn extend(&self, id: &str, expires_at: SystemTime) -> Result<bool, StoreError> {
        todo!("return whether a row changed: {id} {expires_at:?}")
    }

    async fn delete(&self, id: &str) -> Result<(), StoreError> {
        todo!("DELETE FROM sessions WHERE id = {id}")
    }

    async fn delete_for_user(&self, user_id: &str) -> Result<(), StoreError> {
        todo!("DELETE FROM sessions WHERE user_id = {user_id}")
    }
}
```

Three rules keep it secure:

1. **"Must be atomic" means one query.** Reading first and writing after lets two requests at the same moment both
   succeed. A stolen link or code would then work twice. The functions that need it say so.
2. **Let the database refuse duplicates**, with unique indexes:

   | Table | Unique |
   |---|---|
   | Users | `username`, and `email`. Many users may have none |
   | Verifications | `token_hash` |
   | Team members | `team_id` and `user_id` together |
   | Identities | `provider` and `subject` together, and `user_id` and `provider` together |
   | Login attempts | `state_hash` |
   | Two-factor | `user_id` |
   | Pending two-factor logins | `token_hash` |

3. **Pass values as parameters** of the query, never as part of its text.

Rows with an `expires_at` can be deleted once it has passed. In your own store, that is up to you. The ones above do
it by themselves.
