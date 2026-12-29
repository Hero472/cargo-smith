use std::time::SystemTime;

use async_trait::async_trait;

use super::SqlStore;
use super::values::{Row, params};
use crate::stores::{Session, SessionStore, StoreError};

fn read(mut row: Row) -> Result<Session, StoreError> {
    Ok(Session {
        id: row.text()?,
        user_id: row.text()?,
        refresh_id: row.maybe_text()?,
        previous_refresh_id: row.maybe_text()?,
        rotated_at: row.maybe_time()?,
        created_at: row.time()?,
        expires_at: row.time()?,
    })
}

#[async_trait]
impl SessionStore for SqlStore {
    async fn create(&self, session: Session) -> Result<(), StoreError> {
        self.delete_expired("auth_sessions").await;
        self.db
            .execute(
                "INSERT INTO auth_sessions (id, user_id, refresh_id, previous_refresh_id, \
                 rotated_at, created_at, expires_at) VALUES ($1, $2, $3, $4, $5, $6, $7)",
                params![
                    session.id,
                    session.user_id,
                    session.refresh_id,
                    session.previous_refresh_id,
                    session.rotated_at,
                    session.created_at,
                    session.expires_at
                ],
            )
            .await?;
        Ok(())
    }

    async fn find(&self, id: &str) -> Result<Option<Session>, StoreError> {
        let sql = "SELECT id, user_id, refresh_id, previous_refresh_id, rotated_at, created_at, \
            expires_at FROM auth_sessions WHERE id = $1";
        let row = self.db.query_one(sql, params![id]).await?;
        row.map(read).transpose()
    }

    async fn rotate(
        &self,
        id: &str,
        from: &str,
        to: &str,
        expires_at: SystemTime,
    ) -> Result<bool, StoreError> {
        let sql = "UPDATE auth_sessions \
            SET previous_refresh_id = $2, refresh_id = $3, expires_at = $4, rotated_at = $5 \
            WHERE id = $1 AND refresh_id = $2 AND expires_at > $5";
        let params = params![id, from, to, expires_at, SystemTime::now()];
        Ok(self.db.execute(sql, params).await? > 0)
    }

    async fn extend(&self, id: &str, expires_at: SystemTime) -> Result<bool, StoreError> {
        let sql = "UPDATE auth_sessions SET expires_at = $2 WHERE id = $1 AND expires_at > $3";
        let params = params![id, expires_at, SystemTime::now()];
        Ok(self.db.execute(sql, params).await? > 0)
    }

    async fn delete(&self, id: &str) -> Result<(), StoreError> {
        let sql = "DELETE FROM auth_sessions WHERE id = $1";
        self.db.execute(sql, params![id]).await?;
        Ok(())
    }

    async fn delete_for_user(&self, user_id: &str) -> Result<(), StoreError> {
        let sql = "DELETE FROM auth_sessions WHERE user_id = $1";
        self.db.execute(sql, params![user_id]).await?;
        Ok(())
    }
}
