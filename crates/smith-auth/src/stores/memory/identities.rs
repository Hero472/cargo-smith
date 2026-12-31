use std::collections::HashMap;
use std::sync::Mutex;
use std::time::SystemTime;

use async_trait::async_trait;

use crate::common::lock;
use crate::stores::{Identity, IdentityStore, LoginAttempt, StoreError};

/// An [`IdentityStore`] that keeps everything in memory.
#[derive(Default)]
pub struct MemoryIdentities {
    identities: Mutex<Vec<Identity>>,
    attempts: Mutex<HashMap<String, LoginAttempt>>,
}

#[async_trait]
impl IdentityStore for MemoryIdentities {
    async fn create_attempt(&self, attempt: LoginAttempt) -> Result<(), StoreError> {
        let mut attempts = lock(&self.attempts);
        let now = SystemTime::now();
        attempts.retain(|_, other| other.expires_at > now);
        attempts.insert(attempt.state_hash.clone(), attempt);
        Ok(())
    }

    async fn take_attempt(&self, state_hash: &str) -> Result<Option<LoginAttempt>, StoreError> {
        Ok(lock(&self.attempts).remove(state_hash))
    }

    async fn connect(&self, new: Identity) -> Result<bool, StoreError> {
        let mut identities = lock(&self.identities);
        let taken = identities.iter().any(|other| {
            other.provider == new.provider
                && (other.subject == new.subject || other.user_id == new.user_id)
        });
        if !taken {
            identities.push(new);
        }
        Ok(!taken)
    }

    async fn find(&self, provider: &str, subject: &str) -> Result<Option<Identity>, StoreError> {
        let identities = lock(&self.identities);
        let mut identities = identities.iter();
        let found = identities.find(|i| i.provider == provider && i.subject == subject);
        Ok(found.cloned())
    }

    async fn find_for_user(&self, user_id: &str) -> Result<Vec<Identity>, StoreError> {
        let identities = lock(&self.identities);
        let identities = identities.iter().filter(|i| i.user_id == user_id);
        Ok(identities.cloned().collect())
    }

    async fn disconnect(&self, user_id: &str, provider: &str) -> Result<bool, StoreError> {
        let mut identities = lock(&self.identities);
        let before = identities.len();
        identities.retain(|i| i.user_id != user_id || i.provider != provider);
        Ok(identities.len() < before)
    }

    async fn disconnect_all(&self, user_id: &str) -> Result<(), StoreError> {
        lock(&self.identities).retain(|i| i.user_id != user_id);
        Ok(())
    }
}
