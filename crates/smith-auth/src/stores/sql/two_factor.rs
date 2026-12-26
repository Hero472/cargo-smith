use async_trait::async_trait;

use super::SqlStore;
use super::values::{Row, params};
use crate::stores::{PendingLogin, StoreError, TwoFactor, TwoFactorStore};

/// Between the hashes, which are hexadecimal. Using one up leaves an empty place.
const SEPARATOR: &str = ",";

/// Of a SHA-256 in hexadecimal.
const HASH_LENGTH: usize = 64;

fn read(mut row: Row) -> Result<TwoFactor, StoreError> {
    Ok(TwoFactor {
        user_id: row.text()?,
        secret: row.text()?,
        started_at: row.time()?,
        enabled_at: row.maybe_time()?,
        last_step: row.maybe_number()?,
        recovery_hashes: row
            .text()?
            .split(SEPARATOR)
            .filter(|hash| !hash.is_empty())
            .map(str::to_string)
            .collect(),
    })
}

#[async_trait]
impl TwoFactorStore for SqlStore {
    async fn start(&self, new: TwoFactor) -> Result<bool, StoreError> {
        let sql = "INSERT INTO auth_two_factor \
            (user_id, secret, started_at, enabled_at, last_step, recovery_hashes) \
            VALUES ($1, $2, $3, $4, $5, $6) \
            ON CONFLICT (user_id) DO UPDATE SET secret = excluded.secret, \
            started_at = excluded.started_at, enabled_at = excluded.enabled_at, \
            last_step = excluded.last_step, recovery_hashes = excluded.recovery_hashes \
            WHERE auth_two_factor.enabled_at IS NULL";
        let params = params![
            new.user_id,
            new.secret,
            new.started_at,
            new.enabled_at,
            new.last_step,
            new.recovery_hashes.join(SEPARATOR)
        ];
        Ok(self.db.execute(sql, params).await? > 0)
    }

    async fn find(&self, user_id: &str) -> Result<Option<TwoFactor>, StoreError> {
        let sql = "SELECT user_id, secret, started_at, enabled_at, last_step, recovery_hashes \
            FROM auth_two_factor WHERE user_id = $1";
        let row = self.db.query_one(sql, params![user_id]).await?;
        row.map(read).transpose()
    }

    async fn enable(&self, new: TwoFactor) -> Result<bool, StoreError> {
        let sql = "UPDATE auth_two_factor \
            SET started_at = $3, enabled_at = $4, last_step = $5, recovery_hashes = $6 \
            WHERE user_id = $1 AND secret = $2 AND enabled_at IS NULL";
        let params = params![
            new.user_id,
            new.secret,
            new.started_at,
            new.enabled_at,
            new.last_step,
            new.recovery_hashes.join(SEPARATOR)
        ];
        Ok(self.db.execute(sql, params).await? > 0)
    }

    async fn use_step(&self, user_id: &str, step: u64) -> Result<bool, StoreError> {
        let sql = "UPDATE auth_two_factor SET last_step = $2 \
            WHERE user_id = $1 AND (last_step IS NULL OR last_step < $2)";
        Ok(self.db.execute(sql, params![user_id, step]).await? > 0)
    }

    async fn use_recovery_code(&self, user_id: &str, hash: &str) -> Result<bool, StoreError> {
        // A shorter one could match a part of another.
        if hash.len() != HASH_LENGTH {
            return Ok(false);
        }
        let sql = "UPDATE auth_two_factor SET recovery_hashes = replace(recovery_hashes, $2, '') \
            WHERE user_id = $1 AND replace(recovery_hashes, $2, '') <> recovery_hashes";
        Ok(self.db.execute(sql, params![user_id, hash]).await? > 0)
    }

    async fn delete(&self, user_id: &str) -> Result<bool, StoreError> {
        let sql = "DELETE FROM auth_two_factor WHERE user_id = $1";
        Ok(self.db.execute(sql, params![user_id]).await? > 0)
    }

    async fn create_login(&self, login: PendingLogin) -> Result<(), StoreError> {
        self.delete_expired("auth_pending_logins").await;
        let sql = "INSERT INTO auth_pending_logins (token_hash, user_id, expires_at) \
            VALUES ($1, $2, $3)";
        let params = params![login.token_hash, login.user_id, login.expires_at];
        self.db.execute(sql, params).await?;
        Ok(())
    }

    async fn find_login(&self, token_hash: &str) -> Result<Option<PendingLogin>, StoreError> {
        let sql = "SELECT token_hash, user_id, expires_at FROM auth_pending_logins \
            WHERE token_hash = $1";
        let row = self.db.query_one(sql, params![token_hash]).await?;
        row.map(|mut row| {
            Ok(PendingLogin {
                token_hash: row.text()?,
                user_id: row.text()?,
                expires_at: row.time()?,
            })
        })
        .transpose()
    }

    async fn take_login(&self, token_hash: &str) -> Result<bool, StoreError> {
        let sql = "DELETE FROM auth_pending_logins WHERE token_hash = $1";
        Ok(self.db.execute(sql, params![token_hash]).await? > 0)
    }

    async fn delete_logins(&self, user_id: &str) -> Result<(), StoreError> {
        let sql = "DELETE FROM auth_pending_logins WHERE user_id = $1";
        self.db.execute(sql, params![user_id]).await?;
        Ok(())
    }
}
