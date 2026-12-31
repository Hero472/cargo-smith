use async_trait::async_trait;

use crate::stores::types::{Identity, LoginAttempt, StoreError};

/// Where the accounts that users have at other providers are kept, and the logins with
/// them that are not finished yet.
#[async_trait]
pub trait IdentityStore: Send + Sync + 'static {
    async fn create_attempt(&self, attempt: LoginAttempt) -> Result<(), StoreError>;

    /// Deletes an attempt and returns it. It may have expired.
    ///
    /// Must be atomic: of two concurrent calls, one gets it. This is what makes each
    /// login work only once.
    async fn take_attempt(&self, state_hash: &str) -> Result<Option<LoginAttempt>, StoreError>;

    /// Stores an identity. Returns `false` if the `subject` of this provider is stored
    /// already, or the user has another one from this provider.
    ///
    /// Must be atomic: use a unique index on `provider` and `subject`, and one on
    /// `user_id` and `provider`.
    async fn connect(&self, identity: Identity) -> Result<bool, StoreError>;

    async fn find(&self, provider: &str, subject: &str) -> Result<Option<Identity>, StoreError>;

    async fn find_for_user(&self, user_id: &str) -> Result<Vec<Identity>, StoreError>;

    /// Returns `false` if the user has none from this provider.
    async fn disconnect(&self, user_id: &str, provider: &str) -> Result<bool, StoreError>;

    async fn disconnect_all(&self, user_id: &str) -> Result<(), StoreError>;
}
