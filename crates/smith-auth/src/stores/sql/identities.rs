use async_trait::async_trait;

use super::SqlStore;
use super::values::{Row, params};
use crate::stores::{Identity, IdentityStore, LoginAttempt, StoreError};

const SELECT: &str = "SELECT provider, subject, user_id, connected_at FROM auth_identities";

fn read(mut row: Row) -> Result<Identity, StoreError> {
    Ok(Identity {
        provider: row.text()?,
        subject: row.text()?,
        user_id: row.text()?,
        connected_at: row.time()?,
    })
}

fn read_attempt(mut row: Row) -> Result<LoginAttempt, StoreError> {
    Ok(LoginAttempt {
        state_hash: row.text()?,
        browser_hash: row.text()?,
        provider: row.text()?,
        session_id: row.maybe_text()?,
        expires_at: row.time()?,
    })
}

#[async_trait]
impl IdentityStore for SqlStore {
    async fn create_attempt(&self, attempt: LoginAttempt) -> Result<(), StoreError> {
        self.delete_expired("auth_login_attempts").await;
        let sql = "INSERT INTO auth_login_attempts (state_hash, browser_hash, provider, \
            session_id, expires_at) VALUES ($1, $2, $3, $4, $5)";
        let params = params![
            attempt.state_hash,
            attempt.browser_hash,
            attempt.provider,
            attempt.session_id,
            attempt.expires_at
        ];
        self.db.execute(sql, params).await?;
        Ok(())
    }

    async fn take_attempt(&self, state_hash: &str) -> Result<Option<LoginAttempt>, StoreError> {
        let sql = "DELETE FROM auth_login_attempts WHERE state_hash = $1 \
            RETURNING state_hash, browser_hash, provider, session_id, expires_at";
        let row = self.db.query_one(sql, params![state_hash]).await?;
        row.map(read_attempt).transpose()
    }

    async fn connect(&self, new: Identity) -> Result<bool, StoreError> {
        let sql = "INSERT INTO auth_identities (provider, subject, user_id, connected_at) \
            VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING";
        let params = params![new.provider, new.subject, new.user_id, new.connected_at];
        Ok(self.db.execute(sql, params).await? > 0)
    }

    async fn find(&self, provider: &str, subject: &str) -> Result<Option<Identity>, StoreError> {
        let sql = format!("{SELECT} WHERE provider = $1 AND subject = $2");
        let row = self.db.query_one(&sql, params![provider, subject]).await?;
        row.map(read).transpose()
    }

    async fn find_for_user(&self, user_id: &str) -> Result<Vec<Identity>, StoreError> {
        let sql = format!("{SELECT} WHERE user_id = $1 ORDER BY connected_at, provider");
        let rows = self.db.query(&sql, params![user_id]).await?;
        rows.into_iter().map(read).collect()
    }

    async fn disconnect(&self, user_id: &str, provider: &str) -> Result<bool, StoreError> {
        let sql = "DELETE FROM auth_identities WHERE user_id = $1 AND provider = $2";
        Ok(self.db.execute(sql, params![user_id, provider]).await? > 0)
    }

    async fn disconnect_all(&self, user_id: &str) -> Result<(), StoreError> {
        let sql = "DELETE FROM auth_identities WHERE user_id = $1";
        self.db.execute(sql, params![user_id]).await?;
        Ok(())
    }
}
