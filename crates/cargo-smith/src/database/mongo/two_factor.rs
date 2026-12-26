use std::time::Duration;

use async_trait::async_trait;
use mongodb::{
    Collection,
    bson::{DateTime, doc},
    error::{ErrorKind, WriteFailure},
    options::IndexOptions,
};
use serde::{Deserialize, Serialize};
use smith_auth::{PendingLogin, StoreError, TwoFactor, TwoFactorStore};

use super::{DUPLICATE_KEY, Db, create_index, store_error};
use crate::database::DbError;

/// Keeps the two-factor login of each user in the `auth_two_factor` collection,
/// and the logins that wait for a code in `auth_pending_logins`. MongoDB deletes
/// expired ones.
#[derive(Clone)]
pub struct MongoTwoFactor {
    two_factor: Collection<TwoFactorDocument>,
    logins: Collection<LoginDocument>,
}

#[derive(Serialize, Deserialize)]
struct TwoFactorDocument {
    #[serde(rename = "_id")]
    user_id: String,
    secret: String,
    started_at: DateTime,
    enabled_at: Option<DateTime>,
    last_step: Option<i64>,
    recovery_hashes: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct LoginDocument {
    #[serde(rename = "_id")]
    token_hash: String,
    user_id: String,
    expires_at: DateTime,
}

impl MongoTwoFactor {
    /// Opens the collections and creates their indexes.
    pub async fn new(db: &Db) -> Result<Self, DbError> {
        let database = db.client.database(&db.db_name);
        let two_factor = database.collection("auth_two_factor");
        let logins = database.collection("auth_pending_logins");
        let expiry = IndexOptions::builder().expire_after(Duration::ZERO).build();
        for (keys, options) in [
            (doc! { "user_id": 1 }, IndexOptions::default()),
            (doc! { "expires_at": 1 }, expiry),
        ] {
            create_index(&logins, keys, options).await?;
        }
        Ok(Self { two_factor, logins })
    }
}

/// MongoDB has no unsigned numbers. Steps are far from this limit.
fn signed(step: u64) -> i64 {
    i64::try_from(step).unwrap_or(i64::MAX)
}

impl From<TwoFactor> for TwoFactorDocument {
    fn from(t: TwoFactor) -> Self {
        Self {
            user_id: t.user_id,
            secret: t.secret,
            started_at: DateTime::from_system_time(t.started_at),
            enabled_at: t.enabled_at.map(DateTime::from_system_time),
            last_step: t.last_step.map(signed),
            recovery_hashes: t.recovery_hashes,
        }
    }
}

impl TryFrom<TwoFactorDocument> for TwoFactor {
    type Error = StoreError;

    fn try_from(t: TwoFactorDocument) -> Result<Self, StoreError> {
        let negative = |_| StoreError::Other("negative two-factor step".into());
        Ok(Self {
            user_id: t.user_id,
            secret: t.secret,
            started_at: t.started_at.to_system_time(),
            enabled_at: t.enabled_at.map(DateTime::to_system_time),
            last_step: t
                .last_step
                .map(u64::try_from)
                .transpose()
                .map_err(negative)?,
            recovery_hashes: t.recovery_hashes,
        })
    }
}

impl From<PendingLogin> for LoginDocument {
    fn from(l: PendingLogin) -> Self {
        Self {
            token_hash: l.token_hash,
            user_id: l.user_id,
            expires_at: DateTime::from_system_time(l.expires_at),
        }
    }
}

impl From<LoginDocument> for PendingLogin {
    fn from(l: LoginDocument) -> Self {
        Self {
            token_hash: l.token_hash,
            user_id: l.user_id,
            expires_at: l.expires_at.to_system_time(),
        }
    }
}

impl MongoTwoFactor {
    /// Replaces the one that is not enabled, or inserts it. `false` if there is
    /// one that the filter leaves out, as its `_id` is taken.
    async fn replace_or_insert(&self, new: &TwoFactorDocument) -> Result<bool, StoreError> {
        let not_enabled = doc! { "_id": &new.user_id, "enabled_at": null };
        let result = self.two_factor.replace_one(not_enabled, new).upsert(true);
        match result.await {
            Ok(_) => Ok(true),
            Err(err) => match err.kind.as_ref() {
                ErrorKind::Write(WriteFailure::WriteError(e)) if e.code == DUPLICATE_KEY => {
                    Ok(false)
                }
                _ => Err(store_error(err)),
            },
        }
    }
}

#[async_trait]
impl TwoFactorStore for MongoTwoFactor {
    async fn start(&self, new: TwoFactor) -> Result<bool, StoreError> {
        let new = new.into();
        // The first try can also fail because another one was inserted at the same
        // moment. That one can be replaced, unless it is enabled.
        Ok(self.replace_or_insert(&new).await? || self.replace_or_insert(&new).await?)
    }

    async fn find(&self, user_id: &str) -> Result<Option<TwoFactor>, StoreError> {
        let found = self.two_factor.find_one(doc! { "_id": user_id }).await;
        found
            .map_err(store_error)?
            .map(TryInto::try_into)
            .transpose()
    }

    async fn enable(&self, new: TwoFactor) -> Result<bool, StoreError> {
        // MongoDB updates a single document atomically.
        let same = doc! { "_id": &new.user_id, "secret": &new.secret, "enabled_at": null };
        let new = TwoFactorDocument::from(new);
        let result = self.two_factor.replace_one(same, new).await;
        Ok(result.map_err(store_error)?.matched_count > 0)
    }

    async fn use_step(&self, user_id: &str, step: u64) -> Result<bool, StoreError> {
        let step = signed(step);
        let unused = doc! {
            "_id": user_id,
            "$or": [{ "last_step": null }, { "last_step": { "$lt": step } }],
        };
        let set = doc! { "$set": { "last_step": step } };
        let result = self.two_factor.update_one(unused, set).await;
        Ok(result.map_err(store_error)?.matched_count > 0)
    }

    async fn use_recovery_code(&self, user_id: &str, hash: &str) -> Result<bool, StoreError> {
        let unused = doc! { "_id": user_id, "recovery_hashes": hash };
        let remove = doc! { "$pull": { "recovery_hashes": hash } };
        let result = self.two_factor.update_one(unused, remove).await;
        Ok(result.map_err(store_error)?.matched_count > 0)
    }

    async fn delete(&self, user_id: &str) -> Result<bool, StoreError> {
        let result = self.two_factor.delete_one(doc! { "_id": user_id }).await;
        Ok(result.map_err(store_error)?.deleted_count > 0)
    }

    async fn create_login(&self, login: PendingLogin) -> Result<(), StoreError> {
        let result = self.logins.insert_one(LoginDocument::from(login)).await;
        result.map(|_| ()).map_err(store_error)
    }

    async fn find_login(&self, token_hash: &str) -> Result<Option<PendingLogin>, StoreError> {
        let found = self.logins.find_one(doc! { "_id": token_hash }).await;
        Ok(found.map_err(store_error)?.map(Into::into))
    }

    async fn take_login(&self, token_hash: &str) -> Result<bool, StoreError> {
        let result = self.logins.delete_one(doc! { "_id": token_hash }).await;
        Ok(result.map_err(store_error)?.deleted_count > 0)
    }

    async fn delete_logins(&self, user_id: &str) -> Result<(), StoreError> {
        let result = self.logins.delete_many(doc! { "user_id": user_id }).await;
        result.map(|_| ()).map_err(store_error)
    }
}
