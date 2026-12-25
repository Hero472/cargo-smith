use std::time::SystemTime;

use async_trait::async_trait;
use futures::TryStreamExt;
use mongodb::{
    Collection,
    bson::{DateTime, Document, doc, oid::ObjectId},
    error::{Error, ErrorKind, WriteFailure},
    options::IndexOptions,
};
use serde::{Deserialize, Serialize};
use smith_auth::{NewUser, StoreError, UserChange, UserRecord, UserStore};

use super::{Db, create_index, store_error};
use crate::database::DbError;

const DUPLICATE_KEY: i32 = 11000;

/// Keeps users in the `auth_users` collection.
#[derive(Clone)]
pub struct MongoUsers(Collection<UserDocument>);

#[derive(Serialize, Deserialize)]
struct UserDocument {
    #[serde(rename = "_id")]
    id: ObjectId,
    username: Option<String>,
    email: Option<String>,
    email_verified_at: Option<DateTime>,
    password_hash: Option<String>,
    role: String,
    blocked_at: Option<DateTime>,
    blocked_until: Option<DateTime>,
    blocked_reason: Option<String>,
    created_at: DateTime,
    updated_at: DateTime,
}

impl MongoUsers {
    /// Opens the collection and creates its indexes. Usernames and emails are unique.
    pub async fn new(db: &Db) -> Result<Self, DbError> {
        let users = db.client.database(&db.db_name).collection("auth_users");
        for name in ["username", "email"] {
            // Any number of users may lack one of them.
            let unique_if_set = IndexOptions::builder()
                .unique(true)
                .partial_filter_expression(doc! { name: { "$type": "string" } })
                .build();
            create_index(&users, doc! { name: 1 }, unique_if_set).await?;
        }
        create_index(&users, doc! { "role": 1 }, IndexOptions::default()).await?;
        Ok(Self(users))
    }

    async fn find(&self, filter: Document) -> Result<Option<UserRecord>, StoreError> {
        let user = self.0.find_one(filter).await.map_err(store_error)?;
        Ok(user.map(Into::into))
    }
}

/// Tells which unique index a write violated.
fn write_error(err: Error) -> StoreError {
    match err.kind.as_ref() {
        ErrorKind::Write(WriteFailure::WriteError(e)) if e.code == DUPLICATE_KEY => {
            if e.message.contains(" index: email_1 ") {
                StoreError::DuplicateEmail
            } else {
                StoreError::DuplicateUsername
            }
        }
        _ => store_error(err),
    }
}

fn to_date(time: Option<SystemTime>) -> Option<DateTime> {
    time.map(DateTime::from_system_time)
}

impl From<UserDocument> for UserRecord {
    fn from(user: UserDocument) -> Self {
        Self {
            id: user.id.to_hex(),
            username: user.username,
            email: user.email,
            email_verified_at: user.email_verified_at.map(DateTime::to_system_time),
            password_hash: user.password_hash,
            role: user.role,
            blocked_at: user.blocked_at.map(DateTime::to_system_time),
            blocked_until: user.blocked_until.map(DateTime::to_system_time),
            blocked_reason: user.blocked_reason,
            created_at: user.created_at.to_system_time(),
            updated_at: user.updated_at.to_system_time(),
        }
    }
}

#[async_trait]
impl UserStore for MongoUsers {
    async fn find_by_id(&self, id: &str) -> Result<Option<UserRecord>, StoreError> {
        let Ok(id) = ObjectId::parse_str(id) else {
            return Ok(None);
        };
        self.find(doc! { "_id": id }).await
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<UserRecord>, StoreError> {
        self.find(doc! { "username": username }).await
    }

    async fn find_by_email(&self, email: &str) -> Result<Option<UserRecord>, StoreError> {
        self.find(doc! { "email": email }).await
    }

    async fn find_by_role(&self, role: &str) -> Result<Vec<UserRecord>, StoreError> {
        let users = self.0.find(doc! { "role": role }).await;
        let users: Vec<UserDocument> = users
            .map_err(store_error)?
            .try_collect()
            .await
            .map_err(store_error)?;
        Ok(users.into_iter().map(Into::into).collect())
    }

    async fn create(&self, user: NewUser) -> Result<UserRecord, StoreError> {
        let now = DateTime::now();
        let user = UserDocument {
            id: ObjectId::new(),
            username: user.username,
            email: user.email,
            email_verified_at: to_date(user.email_verified_at),
            password_hash: user.password_hash,
            role: user.role,
            blocked_at: None,
            blocked_until: None,
            blocked_reason: None,
            created_at: now,
            updated_at: now,
        };
        self.0.insert_one(&user).await.map_err(write_error)?;
        Ok(user.into())
    }

    async fn update(&self, id: &str, change: UserChange) -> Result<bool, StoreError> {
        let Ok(id) = ObjectId::parse_str(id) else {
            return Ok(false);
        };
        let mut filter = doc! { "_id": id };
        let mut fields = match change {
            UserChange::Password(hash) => doc! { "password_hash": hash },
            UserChange::Role(role) => doc! { "role": role },
            UserChange::Username(username) => doc! { "username": username },
            UserChange::Email {
                address,
                verified_at,
            } => doc! { "email": address, "email_verified_at": to_date(verified_at) },
            UserChange::VerifyEmail { address, at } => {
                filter.insert("email", address);
                doc! { "email_verified_at": DateTime::from_system_time(at) }
            }
            UserChange::Block { at, until, reason } => doc! {
                "blocked_at": DateTime::from_system_time(at),
                "blocked_until": to_date(until),
                "blocked_reason": reason,
            },
            UserChange::Unblock => {
                doc! { "blocked_at": null, "blocked_until": null, "blocked_reason": null }
            }
        };
        fields.insert("updated_at", DateTime::now());
        let result = self.0.update_one(filter, doc! { "$set": fields });
        Ok(result.await.map_err(write_error)?.matched_count > 0)
    }

    async fn delete(&self, id: &str) -> Result<bool, StoreError> {
        let Ok(id) = ObjectId::parse_str(id) else {
            return Ok(false);
        };
        let result = self.0.delete_one(doc! { "_id": id }).await;
        Ok(result.map_err(store_error)?.deleted_count > 0)
    }
}
