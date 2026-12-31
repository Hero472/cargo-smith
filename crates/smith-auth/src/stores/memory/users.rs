use std::sync::Mutex;
use std::time::SystemTime;

use async_trait::async_trait;
use uuid::Uuid;

use crate::common::lock;
use crate::stores::{NewUser, StoreError, UserChange, UserRecord, UserStore};

/// A [`UserStore`] that keeps users in memory.
#[derive(Default)]
pub struct MemoryUsers(Mutex<Vec<UserRecord>>);

impl MemoryUsers {
    fn find(&self, matches: impl Fn(&UserRecord) -> bool) -> Option<UserRecord> {
        lock(&self.0).iter().find(|user| matches(user)).cloned()
    }
}

#[async_trait]
impl UserStore for MemoryUsers {
    async fn find_by_id(&self, id: &str) -> Result<Option<UserRecord>, StoreError> {
        Ok(self.find(|user| user.id == id))
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<UserRecord>, StoreError> {
        Ok(self.find(|user| user.username.as_deref() == Some(username)))
    }

    async fn find_by_email(&self, email: &str) -> Result<Option<UserRecord>, StoreError> {
        Ok(self.find(|user| user.email.as_deref() == Some(email)))
    }

    async fn find_by_role(&self, role: &str) -> Result<Vec<UserRecord>, StoreError> {
        let users = lock(&self.0);
        Ok(users
            .iter()
            .filter(|user| user.role == role)
            .cloned()
            .collect())
    }

    async fn create(&self, user: NewUser) -> Result<UserRecord, StoreError> {
        let mut users = lock(&self.0);
        if user.username.is_some() && users.iter().any(|other| other.username == user.username) {
            return Err(StoreError::DuplicateUsername);
        }
        if user.email.is_some() && users.iter().any(|other| other.email == user.email) {
            return Err(StoreError::DuplicateEmail);
        }
        let now = SystemTime::now();
        let record = UserRecord {
            id: Uuid::now_v7().to_string(),
            username: user.username,
            email: user.email,
            email_verified_at: user.email_verified_at,
            password_hash: user.password_hash,
            role: user.role,
            blocked_at: None,
            blocked_until: None,
            blocked_reason: None,
            created_at: now,
            updated_at: now,
        };
        users.push(record.clone());
        Ok(record)
    }

    async fn update(&self, id: &str, change: UserChange) -> Result<bool, StoreError> {
        let mut users = lock(&self.0);
        if let UserChange::Email { address, .. } = &change
            && users
                .iter()
                .any(|other| other.id != id && other.email.as_ref() == Some(address))
        {
            return Err(StoreError::DuplicateEmail);
        }
        if let UserChange::Username(Some(username)) = &change
            && users
                .iter()
                .any(|other| other.id != id && other.username.as_ref() == Some(username))
        {
            return Err(StoreError::DuplicateUsername);
        }
        let Some(user) = users.iter_mut().find(|user| user.id == id) else {
            return Ok(false);
        };
        match change {
            UserChange::Password(hash) => user.password_hash = Some(hash),
            UserChange::Role(role) => user.role = role,
            UserChange::Username(username) => user.username = username,
            UserChange::Email {
                address,
                verified_at,
            } => {
                user.email = Some(address);
                user.email_verified_at = verified_at;
            }
            UserChange::VerifyEmail { address, at } => {
                if user.email.as_ref() != Some(&address) {
                    return Ok(false);
                }
                user.email_verified_at = Some(at);
            }
            UserChange::Block { at, until, reason } => {
                user.blocked_at = Some(at);
                user.blocked_until = until;
                user.blocked_reason = reason;
            }
            UserChange::Unblock => {
                user.blocked_at = None;
                user.blocked_until = None;
                user.blocked_reason = None;
            }
        }
        user.updated_at = SystemTime::now();
        Ok(true)
    }

    async fn delete(&self, id: &str) -> Result<bool, StoreError> {
        let mut users = lock(&self.0);
        let before = users.len();
        users.retain(|user| user.id != id);
        Ok(users.len() < before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[actix_web::test]
    async fn user_ids_are_uuids() {
        let new_user = NewUser {
            username: Some("ana".into()),
            email: None,
            email_verified_at: None,
            password_hash: None,
            role: "user".into(),
        };
        let user = MemoryUsers::default().create(new_user).await.ok().unwrap();
        assert!(Uuid::parse_str(&user.id).is_ok());
    }
}
