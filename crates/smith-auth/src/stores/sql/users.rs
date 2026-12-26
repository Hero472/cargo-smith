use std::time::SystemTime;

use async_trait::async_trait;
use uuid::Uuid;

use super::SqlStore;
use super::values::{Row, Value, params};
use crate::stores::{NewUser, StoreError, UserChange, UserRecord, UserStore};

const SELECT: &str = "SELECT id, username, email, email_verified_at, password_hash, role, \
    blocked_at, blocked_until, blocked_reason, created_at, updated_at FROM auth_users";

fn read(mut row: Row) -> Result<UserRecord, StoreError> {
    Ok(UserRecord {
        id: row.text()?,
        username: row.maybe_text()?,
        email: row.maybe_text()?,
        email_verified_at: row.maybe_time()?,
        password_hash: row.maybe_text()?,
        role: row.text()?,
        blocked_at: row.maybe_time()?,
        blocked_until: row.maybe_time()?,
        blocked_reason: row.maybe_text()?,
        created_at: row.time()?,
        updated_at: row.time()?,
    })
}

impl SqlStore {
    async fn find_users(&self, filter: &str, value: &str) -> Result<Vec<UserRecord>, StoreError> {
        let sql = format!("{SELECT} WHERE {filter} = $1");
        let rows = self.db.query(&sql, params![value]).await?;
        rows.into_iter().map(read).collect()
    }
}

#[async_trait]
impl UserStore for SqlStore {
    async fn find_by_id(&self, id: &str) -> Result<Option<UserRecord>, StoreError> {
        Ok(self.find_users("id", id).await?.pop())
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<UserRecord>, StoreError> {
        Ok(self.find_users("username", username).await?.pop())
    }

    async fn find_by_email(&self, email: &str) -> Result<Option<UserRecord>, StoreError> {
        Ok(self.find_users("email", email).await?.pop())
    }

    async fn find_by_role(&self, role: &str) -> Result<Vec<UserRecord>, StoreError> {
        self.find_users("role", role).await
    }

    async fn create(&self, user: NewUser) -> Result<UserRecord, StoreError> {
        let now = SystemTime::now();
        let record = UserRecord {
            id: Uuid::now_v7().to_string(),
            username: user.username,
            email: user.email,
            email_verified_at: user.email_verified_at,
            password_hash: user.password_hash,
            role: user.role,
            blocked_at: None,
            blocked_until: None,
            blocked_reason: None,
            created_at: now,
            updated_at: now,
        };
        let user = record.clone();
        self.db
            .execute(
                "INSERT INTO auth_users (id, username, email, email_verified_at, password_hash, \
                 role, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $7)",
                params![
                    user.id,
                    user.username,
                    user.email,
                    user.email_verified_at,
                    user.password_hash,
                    user.role,
                    now
                ],
            )
            .await?;
        Ok(record)
    }

    async fn update(&self, id: &str, change: UserChange) -> Result<bool, StoreError> {
        // `$1` is the ID, and `$2` the time.
        let (set, values) = match change {
            UserChange::Password(hash) => ("password_hash = $3", params![hash]),
            UserChange::Role(role) => ("role = $3", params![role]),
            UserChange::Username(username) => ("username = $3", params![username]),
            UserChange::Email {
                address,
                verified_at,
            } => (
                "email = $3, email_verified_at = $4",
                params![address, verified_at],
            ),
            UserChange::VerifyEmail { address, at } => {
                let sql = "UPDATE auth_users SET updated_at = $2, email_verified_at = $3 \
                    WHERE id = $1 AND email = $4";
                let params = params![id, SystemTime::now(), at, address];
                return Ok(self.db.execute(sql, params).await? > 0);
            }
            UserChange::Block { at, until, reason } => (
                "blocked_at = $3, blocked_until = $4, blocked_reason = $5",
                params![at, until, reason],
            ),
            UserChange::Unblock => (
                "blocked_at = NULL, blocked_until = NULL, blocked_reason = NULL",
                vec![],
            ),
        };
        let sql = format!("UPDATE auth_users SET updated_at = $2, {set} WHERE id = $1");
        let params: Vec<Value> = [params![id, SystemTime::now()], values].concat();
        Ok(self.db.execute(&sql, params).await? > 0)
    }

    async fn delete(&self, id: &str) -> Result<bool, StoreError> {
        let sql = "DELETE FROM auth_users WHERE id = $1";
        Ok(self.db.execute(sql, params![id]).await? > 0)
    }
}
