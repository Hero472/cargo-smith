use std::sync::Mutex;
use std::time::SystemTime;

use async_trait::async_trait;

use crate::common::lock;
use crate::stores::{Purpose, StoreError, Verification, VerificationStore};

/// A [`VerificationStore`] that keeps pending verifications in memory.
#[derive(Default)]
pub struct MemoryVerifications(Mutex<Vec<Verification>>);

#[async_trait]
impl VerificationStore for MemoryVerifications {
    async fn create(&self, verification: Verification) -> Result<(), StoreError> {
        let mut verifications = lock(&self.0);
        let now = SystemTime::now();
        verifications.retain(|other| other.expires_at > now);
        verifications.push(verification);
        Ok(())
    }

    async fn find_by_email(
        &self,
        email: &str,
        purpose: Purpose,
    ) -> Result<Vec<Verification>, StoreError> {
        Ok(lock(&self.0)
            .iter()
            .filter(|v| v.email == email && v.purpose == purpose)
            .cloned()
            .collect())
    }

    async fn find_by_token(&self, token_hash: &str) -> Result<Option<Verification>, StoreError> {
        Ok(lock(&self.0)
            .iter()
            .find(|v| v.token_hash == token_hash)
            .cloned())
    }

    async fn count_attempt(&self, token_hash: &str, max: u32) -> Result<bool, StoreError> {
        let mut verifications = lock(&self.0);
        let found = verifications
            .iter_mut()
            .find(|v| v.token_hash == token_hash && v.code_attempts < max);
        let Some(verification) = found else {
            return Ok(false);
        };
        verification.code_attempts += 1;
        Ok(true)
    }

    async fn take(&self, token_hash: &str) -> Result<bool, StoreError> {
        let mut verifications = lock(&self.0);
        let before = verifications.len();
        verifications.retain(|v| v.token_hash != token_hash);
        Ok(verifications.len() < before)
    }

    async fn delete_for_user(&self, user_id: &str) -> Result<(), StoreError> {
        lock(&self.0).retain(|v| v.user_id != user_id);
        Ok(())
    }
}
