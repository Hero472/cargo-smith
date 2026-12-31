use async_trait::async_trait;

use crate::stores::types::{NewUser, StoreError, UserChange, UserRecord};

/// Where users are kept.
///
/// Usernames and emails are unique. [`Accounts`](crate::Accounts) passes both in
/// lowercase.
#[async_trait]
pub trait UserStore: Send + Sync + 'static {
    async fn find_by_id(&self, id: &str) -> Result<Option<UserRecord>, StoreError>;

    async fn find_by_username(&self, username: &str) -> Result<Option<UserRecord>, StoreError>;

    async fn find_by_email(&self, email: &str) -> Result<Option<UserRecord>, StoreError>;

    /// Finds all users with a role. Only used for super admins, so there are few.
    async fn find_by_role(&self, role: &str) -> Result<Vec<UserRecord>, StoreError>;

    /// Stores a user, assigning the ID, `created_at` and `updated_at`.
    ///
    /// Must return [`StoreError::DuplicateUsername`] or
    /// [`StoreError::DuplicateEmail`] if one is taken, also when two requests
    /// race. In a database, use unique indexes that skip missing values: many
    /// users may have no email, and many no username.
    async fn create(&self, user: NewUser) -> Result<UserRecord, StoreError>;

    /// Applies one change and sets `updated_at`. Returns `false` if nothing
    /// matched: the user does not exist, or [`UserChange::VerifyEmail`] is for an
    /// address they no longer have. Fails like [`create`](Self::create).
    async fn update(&self, id: &str, change: UserChange) -> Result<bool, StoreError>;

    /// Returns `false` if the user does not exist.
    async fn delete(&self, id: &str) -> Result<bool, StoreError>;
}
