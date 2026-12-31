use async_trait::async_trait;

use crate::stores::types::{Purpose, StoreError, Verification};

/// Where pending verifications are kept.
#[async_trait]
pub trait VerificationStore: Send + Sync + 'static {
    async fn create(&self, verification: Verification) -> Result<(), StoreError>;

    /// All verifications sent to an address, in any order. May include expired ones;
    /// callers check `expires_at`.
    async fn find_by_email(
        &self,
        email: &str,
        purpose: Purpose,
    ) -> Result<Vec<Verification>, StoreError>;

    /// Finds one by the hash of the token in its link. It may have expired.
    async fn find_by_token(&self, token_hash: &str) -> Result<Option<Verification>, StoreError>;

    /// Adds one to `code_attempts` if it is below `max`. Returns whether it did.
    ///
    /// Must be atomic, or simultaneous guesses would exceed the limit.
    async fn count_attempt(&self, token_hash: &str, max: u32) -> Result<bool, StoreError>;

    /// Deletes a verification. Returns whether it was there.
    ///
    /// Must be atomic: of two concurrent calls, one gets `true`. This is what
    /// makes links and codes work only once.
    async fn take(&self, token_hash: &str) -> Result<bool, StoreError>;

    async fn delete_for_user(&self, user_id: &str) -> Result<(), StoreError>;
}
