use async_trait::async_trait;

use crate::stores::types::{PendingLogin, StoreError, TwoFactor};

/// Where two-factor logins are kept: one [`TwoFactor`] per user, and the logins that still
/// wait for a code.
#[async_trait]
pub trait TwoFactorStore: Send + Sync + 'static {
    /// Stores one that is not enabled yet, in place of an earlier one. Returns `false`, and
    /// changes nothing, if the user has one that is enabled.
    ///
    /// Must be atomic, or it could replace one that was enabled at the same moment.
    async fn start(&self, two_factor: TwoFactor) -> Result<bool, StoreError>;

    async fn find(&self, user_id: &str) -> Result<Option<TwoFactor>, StoreError>;

    /// Replaces the one of this user, but only if it has the same `secret` and is not enabled
    /// yet. Returns whether it did.
    ///
    /// Must be atomic: of two concurrent calls, one gets `true`.
    async fn enable(&self, two_factor: TwoFactor) -> Result<bool, StoreError>;

    /// Sets `last_step`, but only if it is empty or lower. Returns whether it did.
    ///
    /// Must be atomic: of two concurrent calls, one gets `true`. This is what makes each code
    /// work only once.
    async fn use_step(&self, user_id: &str, step: u64) -> Result<bool, StoreError>;

    /// Removes one of the `recovery_hashes`. Returns whether it was there.
    ///
    /// Must be atomic, as [`use_step`](Self::use_step).
    async fn use_recovery_code(&self, user_id: &str, hash: &str) -> Result<bool, StoreError>;

    /// Returns whether the user had one.
    async fn delete(&self, user_id: &str) -> Result<bool, StoreError>;

    async fn create_login(&self, login: PendingLogin) -> Result<(), StoreError>;

    /// It may have expired.
    async fn find_login(&self, token_hash: &str) -> Result<Option<PendingLogin>, StoreError>;

    /// Deletes a login. Returns whether it was there.
    ///
    /// Must be atomic: of two concurrent calls, one gets `true`.
    async fn take_login(&self, token_hash: &str) -> Result<bool, StoreError>;

    async fn delete_logins(&self, user_id: &str) -> Result<(), StoreError>;
}
