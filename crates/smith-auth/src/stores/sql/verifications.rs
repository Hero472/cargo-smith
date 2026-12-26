use async_trait::async_trait;

use super::SqlStore;
use super::values::{Row, params, unexpected};
use crate::stores::{Purpose, StoreError, Verification, VerificationStore};

const SELECT: &str = "SELECT user_id, purpose, email, token_hash, code_hash, code_attempts, \
    sent_at, expires_at FROM auth_verifications";

fn read(mut row: Row) -> Result<Verification, StoreError> {
    Ok(Verification {
        user_id: row.text()?,
        purpose: Purpose::parse(&row.text()?).ok_or_else(unexpected)?,
        email: row.text()?,
        token_hash: row.text()?,
        code_hash: row.maybe_text()?,
        code_attempts: u32::try_from(row.number()?).map_err(|_| unexpected())?,
        sent_at: row.time()?,
        expires_at: row.time()?,
    })
}

#[async_trait]
impl VerificationStore for SqlStore {
    async fn create(&self, new: Verification) -> Result<(), StoreError> {
        self.delete_expired("auth_verifications").await;
        self.db
            .execute(
                "INSERT INTO auth_verifications (user_id, purpose, email, token_hash, code_hash, \
                 code_attempts, sent_at, expires_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                params![
                    new.user_id,
                    new.purpose.as_str(),
                    new.email,
                    new.token_hash,
                    new.code_hash,
                    u64::from(new.code_attempts),
                    new.sent_at,
                    new.expires_at
                ],
            )
            .await?;
        Ok(())
    }

    async fn find_by_email(
        &self,
        email: &str,
        purpose: Purpose,
    ) -> Result<Vec<Verification>, StoreError> {
        let sql = format!("{SELECT} WHERE email = $1 AND purpose = $2");
        let rows = self.db.query(&sql, params![email, purpose.as_str()]);
        rows.await?.into_iter().map(read).collect()
    }

    async fn find_by_token(&self, token_hash: &str) -> Result<Option<Verification>, StoreError> {
        let sql = format!("{SELECT} WHERE token_hash = $1");
        let row = self.db.query_one(&sql, params![token_hash]).await?;
        row.map(read).transpose()
    }

    async fn count_attempt(&self, token_hash: &str, max: u32) -> Result<bool, StoreError> {
        let sql = "UPDATE auth_verifications SET code_attempts = code_attempts + 1 \
            WHERE token_hash = $1 AND code_attempts < $2";
        let params = params![token_hash, u64::from(max)];
        Ok(self.db.execute(sql, params).await? > 0)
    }

    async fn take(&self, token_hash: &str) -> Result<bool, StoreError> {
        let sql = "DELETE FROM auth_verifications WHERE token_hash = $1";
        Ok(self.db.execute(sql, params![token_hash]).await? > 0)
    }

    async fn delete_for_user(&self, user_id: &str) -> Result<(), StoreError> {
        let sql = "DELETE FROM auth_verifications WHERE user_id = $1";
        self.db.execute(sql, params![user_id]).await?;
        Ok(())
    }
}
