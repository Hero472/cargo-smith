use std::time::Duration;

use async_trait::async_trait;
use futures::TryStreamExt;
use mongodb::{
    Collection,
    bson::{DateTime, doc},
    error::{ErrorKind, WriteFailure},
    options::IndexOptions,
};
use serde::{Deserialize, Serialize};
use smith_auth::{Identity, IdentityStore, LoginAttempt, StoreError};

use super::{DUPLICATE_KEY, Db, create_index, store_error};
use crate::database::DbError;

/// Keeps the accounts of Google and others in the `auth_identities` collection,
/// and the logins that are under way in `auth_login_attempts`. MongoDB deletes
/// expired ones.
#[derive(Clone)]
pub struct MongoIdentities {
    identities: Collection<IdentityDocument>,
    attempts: Collection<AttemptDocument>,
}

#[derive(Serialize, Deserialize)]
struct IdentityDocument {
    provider: String,
    subject: String,
    user_id: String,
    connected_at: DateTime,
}

#[derive(Serialize, Deserialize)]
struct AttemptDocument {
    #[serde(rename = "_id")]
    state_hash: String,
    browser_hash: String,
    provider: String,
    session_id: Option<String>,
    expires_at: DateTime,
}

impl MongoIdentities {
    /// Opens the collections and creates their indexes.
    pub async fn new(db: &Db) -> Result<Self, DbError> {
        let database = db.client.database(&db.db_name);
        let identities = database.collection("auth_identities");
        let attempts = database.collection("auth_login_attempts");
        let unique = IndexOptions::builder().unique(true).build();
        let expiry = IndexOptions::builder().expire_after(Duration::ZERO).build();
        for keys in [
            doc! { "provider": 1, "subject": 1 },
            doc! { "user_id": 1, "provider": 1 },
        ] {
            create_index(&identities, keys, unique.clone()).await?;
        }
        create_index(&attempts, doc! { "expires_at": 1 }, expiry).await?;
        Ok(Self {
            identities,
            attempts,
        })
    }
}

impl From<Identity> for IdentityDocument {
    fn from(i: Identity) -> Self {
        Self {
            provider: i.provider,
            subject: i.subject,
            user_id: i.user_id,
            connected_at: DateTime::from_system_time(i.connected_at),
        }
    }
}

impl From<IdentityDocument> for Identity {
    fn from(i: IdentityDocument) -> Self {
        Self {
            provider: i.provider,
            subject: i.subject,
            user_id: i.user_id,
            connected_at: i.connected_at.to_system_time(),
        }
    }
}

impl From<LoginAttempt> for AttemptDocument {
    fn from(a: LoginAttempt) -> Self {
        Self {
            state_hash: a.state_hash,
            browser_hash: a.browser_hash,
            provider: a.provider,
            session_id: a.session_id,
            expires_at: DateTime::from_system_time(a.expires_at),
        }
    }
}

impl From<AttemptDocument> for LoginAttempt {
    fn from(a: AttemptDocument) -> Self {
        Self {
            state_hash: a.state_hash,
            browser_hash: a.browser_hash,
            provider: a.provider,
            session_id: a.session_id,
            expires_at: a.expires_at.to_system_time(),
        }
    }
}

#[async_trait]
impl IdentityStore for MongoIdentities {
    async fn create_attempt(&self, attempt: LoginAttempt) -> Result<(), StoreError> {
        let result = self.attempts.insert_one(AttemptDocument::from(attempt));
        result.await.map(|_| ()).map_err(store_error)
    }

    async fn take_attempt(&self, state_hash: &str) -> Result<Option<LoginAttempt>, StoreError> {
        let taken = self
            .attempts
            .find_one_and_delete(doc! { "_id": state_hash });
        Ok(taken.await.map_err(store_error)?.map(Into::into))
    }

    async fn connect(&self, new: Identity) -> Result<bool, StoreError> {
        // The unique indexes refuse what is taken.
        let result = self.identities.insert_one(IdentityDocument::from(new));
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

    async fn find(&self, provider: &str, subject: &str) -> Result<Option<Identity>, StoreError> {
        let filter = doc! { "provider": provider, "subject": subject };
        let found = self.identities.find_one(filter).await;
        Ok(found.map_err(store_error)?.map(Into::into))
    }

    async fn find_for_user(&self, user_id: &str) -> Result<Vec<Identity>, StoreError> {
        let found = self.identities.find(doc! { "user_id": user_id }).await;
        let documents = found.map_err(store_error)?.try_collect::<Vec<_>>().await;
        let documents = documents.map_err(store_error)?;
        Ok(documents.into_iter().map(Into::into).collect())
    }

    async fn disconnect(&self, user_id: &str, provider: &str) -> Result<bool, StoreError> {
        let filter = doc! { "user_id": user_id, "provider": provider };
        let result = self.identities.delete_one(filter).await;
        Ok(result.map_err(store_error)?.deleted_count > 0)
    }

    async fn disconnect_all(&self, user_id: &str) -> Result<(), StoreError> {
        let result = self.identities.delete_many(doc! { "user_id": user_id });
        result.await.map(|_| ()).map_err(store_error)
    }
}
