use mongodb::{Client, Collection, bson::{Bson, Document, doc, oid::ObjectId}};
use serde::{de::DeserializeOwned, Serialize};
use futures::TryStreamExt;
use async_trait::async_trait;

use crate::common::extractors::pagination::{PaginatedResponse, PaginationQuery, SortDirection};
use crate::database::repository::{DbError, Repository};

/// MongoDB implementation of the [`Repository`] trait.
pub struct MongoRepository<T>
where
    T: Serialize + DeserializeOwned + Unpin + Send + Sync,
{
    collection: Collection<T>,
}

impl<T> MongoRepository<T>
where
    T: Serialize + DeserializeOwned + Unpin + Send + Sync,
{
    /// Creates a new repository connected to the given MongoDB instance.
    pub async fn new(uri: &str, db_name: &str, collection_name: &str) -> Result<Self, DbError> {
        let client = Client::with_uri_str(uri)
            .await
            .map_err(|e| DbError::Connection(e.to_string()))?;
        let collection = client.database(db_name).collection::<T>(collection_name);
        Ok(Self { collection })
    }

    /// Returns a reference to the underlying MongoDB collection.
    pub fn collection(&self) -> &Collection<T> {
        &self.collection
    }
}

#[async_trait]
impl<T> Repository<T> for MongoRepository<T>
where
    T: Serialize + DeserializeOwned + Unpin + Send + Sync + 'static,
{
    async fn find_all(&self) -> Result<Vec<T>, DbError> {
        self.collection
            .find(Document::new())
            .await
            .map_err(|e| DbError::Database(e.to_string()))?
            .try_collect()
            .await
            .map_err(|e| DbError::Database(e.to_string()))
    }

    async fn find_by_id(&self, id: &str) -> Result<Option<T>, DbError> {
        let obj_id = ObjectId::parse_str(id)
            .map_err(|_| DbError::InvalidId(format!("invalid id: {}", id)))?;
        let filter = doc! { "_id": obj_id };
        self.collection
            .find_one(filter)
            .await
            .map_err(|e| DbError::Database(e.to_string()))
    }

    async fn create(&self, item: &T) -> Result<(), DbError> {
        self.collection
            .insert_one(item)
            .await
            .map_err(|e| DbError::Database(e.to_string()))?;
        Ok(())
    }

    async fn update(&self, id: &str, item: &T) -> Result<bool, DbError> {
        let obj_id = ObjectId::parse_str(id)
            .map_err(|_| DbError::InvalidId(format!("invalid id: {}", id)))?;
        let filter = doc! { "_id": obj_id };
        let update = mongodb::bson::doc! { "$set": mongodb::bson::to_document(item).map_err(|e| DbError::Serialization(e.to_string()))? };
        let result = self.collection
            .update_one(filter, update)
            .await
            .map_err(|e| DbError::Database(e.to_string()))?;
        Ok(result.matched_count > 0)
    }

    async fn delete(&self, id: &str) -> Result<bool, DbError> {
        let obj_id = ObjectId::parse_str(id)
            .map_err(|_| DbError::InvalidId(format!("invalid id: {}", id)))?;
        let filter = doc! { "_id": obj_id };
        let result = self.collection
            .delete_one(filter)
            .await
            .map_err(|e| DbError::Database(e.to_string()))?;
        Ok(result.deleted_count > 0)
    }

    async fn find_paginated(
        &self,
        query: &PaginationQuery,
        searchable: &[&str],
    ) -> Result<PaginatedResponse<T>, DbError> {
        let filter = query.to_filter(searchable);
        let sort = query.to_sort();

        let total = self.collection
            .count_documents(filter.clone())
            .await
            .map_err(|e| DbError::Database(e.to_string()))?;

        let mut cursor = self.collection
            .find(filter)
            .limit(query.get_limit())
            .skip(query.skip())
            .sort(sort)
            .await
            .map_err(|e| DbError::Database(e.to_string()))?;

        let mut items = Vec::with_capacity(usize::try_from(query.get_limit()).unwrap_or(0));
        while let Ok(Some(item)) = cursor.try_next().await {
            items.push(item);
        }

        Ok(PaginatedResponse::new(items, total, query))
    }
}

/// MongoDB connection handle.
pub struct Db {
    pub client: Client,
    pub db_name: String,
}

impl Db {
    pub async fn connect(uri: &str, db_name: &str) -> Result<Self, DbError> {
        let client = Client::with_uri_str(uri)
            .await
            .map_err(|e| DbError::Connection(e.to_string()))?;
        Ok(Self { client, db_name: db_name.to_string() })
    }

    /// Creates a repository for the given collection name.
    pub fn collection<T>(&self, name: &str) -> MongoRepository<T>
    where
        T: Serialize + DeserializeOwned + Unpin + Send + Sync,
    {
        MongoRepository {
            collection: self.client.database(&self.db_name).collection::<T>(name),
        }
    }

    pub async fn start_transaction(&self) -> Result<mongodb::ClientSession, DbError> {
        let mut session = self.client
            .start_session()
            .await
            .map_err(|e| DbError::Database(e.to_string()))?;
        session.start_transaction()
            .await
            .map_err(|e| DbError::Database(e.to_string()))?;
        Ok(session)
    }

    pub async fn commit_transaction(&self, mut session: mongodb::ClientSession) -> Result<(), DbError> {
        session.commit_transaction().await.map_err(|e| DbError::Database(e.to_string()))
    }

    pub async fn abort_transaction(&self, mut session: mongodb::ClientSession) -> Result<(), DbError> {
        session.abort_transaction().await.map_err(|e| DbError::Database(e.to_string()))
    }
}

/// Extension trait for converting pagination queries into MongoDB filters and sort documents.
pub trait MongoPaginationExt {
    fn to_filter(&self, searchable_fields: &[&str]) -> Document;
    fn to_sort(&self) -> Document;
}

impl MongoPaginationExt for PaginationQuery {
    fn to_filter(&self, searchable_fields: &[&str]) -> Document {
        let mut filter = doc! {};

        if let Some(ref query) = self.q {
            if !query.is_empty() {
                let regex = doc! { "$regex": query, "$options": "i" };
                let or: Vec<Document> = searchable_fields.iter()
                    .map(|&f| doc! { f: regex.clone() })
                    .collect();
                if !or.is_empty() { filter.insert("$or", or); }
            }
        }

        for (key, value) in &self.filters {
            let bson_val = match value.to_lowercase().as_str() {
                "true" => Bson::Boolean(true),
                "false" => Bson::Boolean(false),
                _ => {
                    if let Ok(i) = value.parse::<i64>() { Bson::Int64(i) }
                    else if let Ok(f) = value.parse::<f64>() { Bson::Double(f) }
                    else { Bson::String(value.to_string()) }
                }
            };
            filter.insert(key, bson_val);
        }

        filter
    }

    fn to_sort(&self) -> Document {
        let field = self.sort_by.as_deref().unwrap_or("_id");
        let order = self.sort_order.as_ref().unwrap_or(&SortDirection::Desc).to_int();
        doc! { field: order }
    }
}