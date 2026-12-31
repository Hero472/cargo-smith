use std::collections::HashMap;
use std::sync::Mutex;
use std::time::SystemTime;

use async_trait::async_trait;

use crate::common::lock;
use crate::stores::{Session, SessionStore, StoreError};

/// A [`SessionStore`] that keeps logins in memory.
#[derive(Default)]
pub struct MemorySessions(Mutex<HashMap<String, Session>>);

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
