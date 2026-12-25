# Your database

`smith-auth` does not know your database. It asks for what it needs through traits called stores, and you only
need the ones for the features you use:

| Store | For | Memory | MongoDB, in [`cargo-smith`](https://crates.io/crates/cargo-smith) |
|---|---|---|---|
| `UserStore` | Always | `MemoryUsers` | `MongoUsers` |
| `SessionStore` | Always | `MemorySessions` | `MongoSessions` |
| `VerificationStore` | `with_email` | `MemoryVerifications` | `MongoVerifications` |
| `TeamStore` | `with_teams` | `MemoryTeams` | `MongoTeams` |
| `IdentityStore` | `with_providers` | `MemoryIdentities` | Not yet |
| `TwoFactorStore` | `with_two_factor` | `MemoryTwoFactor` | Not yet |

**The memory ones forget everything when the app stops.** They are for tests and for trying things out. With
`MemoryTwoFactor`, a restart even turns two-factor login off for everyone.

There is nothing for PostgreSQL or SQLite yet.

## Writing your own

Each trait is a list of small functions, such as "find a user by email". Start from the memory version, which is
short: [`src/stores/memory.rs`](../src/stores/memory.rs).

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

Rows with an `expires_at` can be deleted once it has passed. Nothing does that for you, but MongoDB does it with
the stores of `cargo-smith`.
