use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use mongodb::{
    Collection,
    bson::{DateTime, doc},
    options::IndexOptions,
};
use serde::{Deserialize, Serialize};
use smith_auth::{Session, SessionStore, StoreError};

use super::{Db, create_index, store_error};
use crate::database::DbError;

/// Keeps logins in the `auth_sessions` collection. MongoDB deletes expired ones.
#[derive(Clone)]
pub struct MongoSessions(Collection<SessionDocument>);

#[derive(Serialize, Deserialize)]
struct SessionDocument {
    #[serde(rename = "_id")]
    id: String,
    user_id: String,
    refresh_id: Option<String>,
    previous_refresh_id: Option<String>,
    rotated_at: Option<DateTime>,
    /// Missing in logins stored by earlier versions.
    created_at: Option<DateTime>,
    expires_at: DateTime,
}

impl MongoSessions {
    /// Opens the collection and creates its indexes.
    pub async fn new(db: &Db) -> Result<Self, DbError> {
        let sessions = db.client.database(&db.db_name).collection("auth_sessions");
        let expiry = IndexOptions::builder().expire_after(Duration::ZERO).build();
        create_index(&sessions, doc! { "expires_at": 1 }, expiry).await?;
        create_index(&sessions, doc! { "user_id": 1 }, IndexOptions::default()).await?;
        Ok(Self(sessions))
    }
}

#[async_trait]
impl SessionStore for MongoSessions {
    async fn create(&self, session: Session) -> Result<(), StoreError> {
        let session = SessionDocument {
            id: session.id,
            user_id: session.user_id,
            refresh_id: session.refresh_id,
            previous_refresh_id: session.previous_refresh_id,
            rotated_at: session.rotated_at.map(DateTime::from_system_time),
            created_at: Some(DateTime::from_system_time(session.created_at)),
            expires_at: DateTime::from_system_time(session.expires_at),
        };
        self.0.insert_one(session).await.map_err(store_error)?;
        Ok(())
    }

    async fn find(&self, id: &str) -> Result<Option<Session>, StoreError> {
        let session = self.0.find_one(doc! { "_id": id }).await;
        Ok(session.map_err(store_error)?.map(|session| Session {
            id: session.id,
            user_id: session.user_id,
            refresh_id: session.refresh_id,
            previous_refresh_id: session.previous_refresh_id,
            rotated_at: session.rotated_at.map(DateTime::to_system_time),
            created_at: session
                .created_at
                .map_or(SystemTime::UNIX_EPOCH, DateTime::to_system_time),
            expires_at: session.expires_at.to_system_time(),
        }))
    }

    async fn rotate(
        &self,
        id: &str,
        from: &str,
        to: &str,
        expires_at: SystemTime,
    ) -> Result<bool, StoreError> {
        // MongoDB updates a single document atomically.
        let current = doc! {
            "_id": id,
            "refresh_id": from,
            "expires_at": { "$gt": DateTime::now() },
        };
        let next = doc! { "$set": {
            "refresh_id": to,
            "previous_refresh_id": from,
            "rotated_at": DateTime::now(),
            "expires_at": DateTime::from_system_time(expires_at),
        } };
        let result = self.0.update_one(current, next).await;
        Ok(result.map_err(store_error)?.matched_count > 0)
    }

    async fn extend(&self, id: &str, expires_at: SystemTime) -> Result<bool, StoreError> {
        let current = doc! { "_id": id, "expires_at": { "$gt": DateTime::now() } };
        let next = doc! { "$set": { "expires_at": DateTime::from_system_time(expires_at) } };
        let result = self.0.update_one(current, next).await;
        Ok(result.map_err(store_error)?.matched_count > 0)
    }

    async fn delete(&self, id: &str) -> Result<(), StoreError> {
        let result = self.0.delete_one(doc! { "_id": id }).await;
        result.map(|_| ()).map_err(store_error)
    }

    async fn delete_for_user(&self, user_id: &str) -> Result<(), StoreError> {
        let result = self.0.delete_many(doc! { "user_id": user_id }).await;
        result.map(|_| ()).map_err(store_error)
    }
}
