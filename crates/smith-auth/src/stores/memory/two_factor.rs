use std::collections::HashMap;
use std::sync::Mutex;
use std::time::SystemTime;

use async_trait::async_trait;

use crate::common::lock;
use crate::stores::{PendingLogin, StoreError, TwoFactor, TwoFactorStore};

/// A [`TwoFactorStore`] that keeps everything in memory. **A restart turns two-factor login
/// off for everyone**, so it is only for tests and experiments.
#[derive(Default)]
pub struct MemoryTwoFactor {
    users: Mutex<HashMap<String, TwoFactor>>,
    logins: Mutex<HashMap<String, PendingLogin>>,
}

#[async_trait]
impl TwoFactorStore for MemoryTwoFactor {
    async fn start(&self, new: TwoFactor) -> Result<bool, StoreError> {
        let mut users = lock(&self.users);
        let old = users.get(&new.user_id);
        let enabled = old.is_some_and(|old| old.enabled_at.is_some());
        if !enabled {
            users.insert(new.user_id.clone(), new);
        }
        Ok(!enabled)
    }

    async fn find(&self, user_id: &str) -> Result<Option<TwoFactor>, StoreError> {
        Ok(lock(&self.users).get(user_id).cloned())
    }

    async fn enable(&self, new: TwoFactor) -> Result<bool, StoreError> {
        let mut users = lock(&self.users);
        let Some(old) = users.get_mut(&new.user_id) else {
            return Ok(false);
        };
        let same = old.enabled_at.is_none() && old.secret == new.secret;
        if same {
            *old = new;
        }
        Ok(same)
    }

    async fn use_step(&self, user_id: &str, step: u64) -> Result<bool, StoreError> {
        let mut users = lock(&self.users);
        let Some(user) = users.get_mut(user_id) else {
            return Ok(false);
        };
        let newer = user.last_step.is_none_or(|last| last < step);
        if newer {
            user.last_step = Some(step);
        }
        Ok(newer)
    }

    async fn use_recovery_code(&self, user_id: &str, hash: &str) -> Result<bool, StoreError> {
        let mut users = lock(&self.users);
        let Some(user) = users.get_mut(user_id) else {
            return Ok(false);
        };
        let before = user.recovery_hashes.len();
        user.recovery_hashes.retain(|other| other != hash);
        Ok(user.recovery_hashes.len() < before)
    }

    async fn delete(&self, user_id: &str) -> Result<bool, StoreError> {
        Ok(lock(&self.users).remove(user_id).is_some())
    }

    async fn create_login(&self, login: PendingLogin) -> Result<(), StoreError> {
        let mut logins = lock(&self.logins);
        let now = SystemTime::now();
        logins.retain(|_, other| other.expires_at > now);
        logins.insert(login.token_hash.clone(), login);
        Ok(())
    }

    async fn find_login(&self, token_hash: &str) -> Result<Option<PendingLogin>, StoreError> {
        Ok(lock(&self.logins).get(token_hash).cloned())
    }

    async fn take_login(&self, token_hash: &str) -> Result<bool, StoreError> {
        Ok(lock(&self.logins).remove(token_hash).is_some())
    }

    async fn delete_logins(&self, user_id: &str) -> Result<(), StoreError> {
        lock(&self.logins).retain(|_, login| login.user_id != user_id);
        Ok(())
    }
}
