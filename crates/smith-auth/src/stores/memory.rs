//! In-memory stores for tests and experiments. Everything is lost on restart.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::SystemTime;

use async_trait::async_trait;
use uuid::Uuid;

use super::{
    NewUser, Purpose, Session, SessionStore, StoreError, UserChange, UserRecord, UserStore,
    Verification, VerificationStore,
};
use crate::common::lock;

/// A [`UserStore`] that keeps users in memory.
#[derive(Default)]
pub struct MemoryUsers(Mutex<Vec<UserRecord>>);

/// A [`SessionStore`] that keeps logins in memory.
#[derive(Default)]
pub struct MemorySessions(Mutex<HashMap<String, Session>>);

/// A [`VerificationStore`] that keeps pending verifications in memory.
#[derive(Default)]
pub struct MemoryVerifications(Mutex<Vec<Verification>>);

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

#[async_trait]
impl SessionStore for MemorySessions {
    async fn create(&self, session: Session) -> Result<(), StoreError> {
        let mut sessions = lock(&self.0);
        let now = SystemTime::now();
        sessions.retain(|_, s| s.expires_at > now);
        sessions.insert(session.id.clone(), session);
        Ok(())
    }

    async fn find(&self, id: &str) -> Result<Option<Session>, StoreError> {
        Ok(lock(&self.0).get(id).cloned())
    }

    async fn rotate(
        &self,
        id: &str,
        from: &str,
        to: &str,
        expires_at: SystemTime,
    ) -> Result<bool, StoreError> {
        let mut sessions = lock(&self.0);
        let current = sessions
            .get_mut(id)
            .filter(|s| s.refresh_id.as_deref() == Some(from) && s.expires_at > SystemTime::now());
        let Some(session) = current else {
            return Ok(false);
        };
        session.previous_refresh_id = session.refresh_id.replace(to.to_string());
        session.rotated_at = Some(SystemTime::now());
        session.expires_at = expires_at;
        Ok(true)
    }

    async fn extend(&self, id: &str, expires_at: SystemTime) -> Result<bool, StoreError> {
        let mut sessions = lock(&self.0);
        let current = sessions.get_mut(id);
        let Some(session) = current.filter(|s| s.expires_at > SystemTime::now()) else {
            return Ok(false);
        };
        session.expires_at = expires_at;
        Ok(true)
    }

    async fn delete(&self, id: &str) -> Result<(), StoreError> {
        lock(&self.0).remove(id);
        Ok(())
    }

    async fn delete_for_user(&self, user_id: &str) -> Result<(), StoreError> {
        lock(&self.0).retain(|_, s| s.user_id != user_id);
        Ok(())
    }
}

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
