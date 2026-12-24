use std::time::SystemTime;

use async_trait::async_trait;

use super::types::{Session, StoreError};

/// Where logins are kept, so that they can be ended.
#[async_trait]
pub trait SessionStore: Send + Sync + 'static {
    async fn create(&self, session: Session) -> Result<(), StoreError>;

    /// May return expired sessions; callers check `expires_at`.
    async fn find(&self, id: &str) -> Result<Option<Session>, StoreError>;

    /// Replaces the refresh ID and expiry of a session, if its current refresh
    /// ID is `from` and it has not expired. Returns whether it did.
    ///
    /// Also stores `from` as `previous_refresh_id` and the current time as
    /// `rotated_at`.
    ///
    /// Must be atomic: of two concurrent calls with the same `from`, one succeeds.
    async fn rotate(
        &self,
        id: &str,
        from: &str,
        to: &str,
        expires_at: SystemTime,
    ) -> Result<bool, StoreError>;

    async fn delete(&self, id: &str) -> Result<(), StoreError>;

    async fn delete_for_user(&self, user_id: &str) -> Result<(), StoreError>;
}
