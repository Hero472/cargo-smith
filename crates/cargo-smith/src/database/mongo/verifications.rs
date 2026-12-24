use std::time::Duration;

use async_trait::async_trait;
use futures::TryStreamExt;
use mongodb::{
    Collection,
    bson::{DateTime, doc},
    options::IndexOptions,
};
use serde::{Deserialize, Serialize};
use smith_auth::{Purpose, StoreError, Verification, VerificationStore};

use super::{Db, create_index, store_error};
use crate::database::DbError;

/// Keeps pending verifications in the `auth_verifications` collection. MongoDB
/// deletes expired ones.
#[derive(Clone)]
pub struct MongoVerifications(Collection<VerificationDocument>);

#[derive(Serialize, Deserialize)]
struct VerificationDocument {
    user_id: String,
    purpose: String,
    email: String,
    token_hash: String,
    code_hash: Option<String>,
    code_attempts: u32,
    sent_at: DateTime,
    expires_at: DateTime,
}

impl MongoVerifications {
    /// Opens the collection and creates its indexes.
    pub async fn new(db: &Db) -> Result<Self, DbError> {
        let database = db.client.database(&db.db_name);
        let verifications = database.collection("auth_verifications");
        let unique = IndexOptions::builder().unique(true).build();
        let expiry = IndexOptions::builder().expire_after(Duration::ZERO).build();
        for (keys, options) in [
            (doc! { "email": 1 }, IndexOptions::default()),
            (doc! { "user_id": 1 }, IndexOptions::default()),
            (doc! { "token_hash": 1 }, unique),
            (doc! { "expires_at": 1 }, expiry),
        ] {
            create_index(&verifications, keys, options).await?;
        }
        Ok(Self(verifications))
    }
}

impl From<Verification> for VerificationDocument {
    fn from(v: Verification) -> Self {
        Self {
            user_id: v.user_id,
            purpose: v.purpose.as_str().to_string(),
            email: v.email,
            token_hash: v.token_hash,
            code_hash: v.code_hash,
            code_attempts: v.code_attempts,
            sent_at: DateTime::from_system_time(v.sent_at),
            expires_at: DateTime::from_system_time(v.expires_at),
        }
    }
}

impl TryFrom<VerificationDocument> for Verification {
    type Error = StoreError;

    fn try_from(v: VerificationDocument) -> Result<Self, StoreError> {
        let unknown = || StoreError::Other(format!("unknown purpose '{}'", v.purpose));
        Ok(Self {
            purpose: Purpose::parse(&v.purpose).ok_or_else(unknown)?,
            user_id: v.user_id,
            email: v.email,
            token_hash: v.token_hash,
            code_hash: v.code_hash,
            code_attempts: v.code_attempts,
            sent_at: v.sent_at.to_system_time(),
            expires_at: v.expires_at.to_system_time(),
        })
    }
}

#[async_trait]
impl VerificationStore for MongoVerifications {
    async fn create(&self, verification: Verification) -> Result<(), StoreError> {
        let result = self
            .0
            .insert_one(VerificationDocument::from(verification))
            .await;
        result.map(|_| ()).map_err(store_error)
    }

    async fn find_by_email(
        &self,
        email: &str,
        purpose: Purpose,
    ) -> Result<Vec<Verification>, StoreError> {
        let filter = doc! { "email": email, "purpose": purpose.as_str() };
        let found = self.0.find(filter).await.map_err(store_error)?;
        let documents: Vec<_> = found.try_collect().await.map_err(store_error)?;
        documents.into_iter().map(TryInto::try_into).collect()
    }

    async fn find_by_token(&self, token_hash: &str) -> Result<Option<Verification>, StoreError> {
        let found = self.0.find_one(doc! { "token_hash": token_hash }).await;
        found
            .map_err(store_error)?
            .map(TryInto::try_into)
            .transpose()
    }

    async fn count_attempt(&self, token_hash: &str, max: u32) -> Result<bool, StoreError> {
        // MongoDB updates a single document atomically.
        let below_limit = doc! { "token_hash": token_hash, "code_attempts": { "$lt": max } };
        let add_one = doc! { "$inc": { "code_attempts": 1 } };
        let result = self.0.update_one(below_limit, add_one).await;
        Ok(result.map_err(store_error)?.matched_count > 0)
    }

    async fn take(&self, token_hash: &str) -> Result<bool, StoreError> {
        let result = self.0.delete_one(doc! { "token_hash": token_hash }).await;
        Ok(result.map_err(store_error)?.deleted_count > 0)
    }

    async fn delete_for_user(&self, user_id: &str) -> Result<(), StoreError> {
        let result = self.0.delete_many(doc! { "user_id": user_id }).await;
        result.map(|_| ()).map_err(store_error)
    }
}
