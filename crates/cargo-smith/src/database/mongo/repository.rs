use async_trait::async_trait;
use futures::TryStreamExt;
use mongodb::{
    Collection,
    bson::{Document, doc, oid::ObjectId},
};
use serde::{Serialize, de::DeserializeOwned};

use super::documents::{from_document, id_to_bson, to_document};
use super::pagination::MongoPaginationExt;
use super::{Db, OwnedRepository, database_error};
use crate::common::extractors::pagination::{PaginatedResponse, PaginationQuery};
use crate::database::{DbError, QueryFields, Repository};

/// MongoDB implementation of the [`Repository`] trait.
///
/// Models declare their ID as a plain string, keeping them independent of
/// MongoDB: `#[serde(rename = "_id")] id: Option<String>`. The repository stores
/// it as a native `ObjectId` and converts it back when reading.
#[derive(Clone)]
pub struct MongoRepository<T: Send + Sync> {
    collection: Collection<T>,
    /// Limits everything to items with this field and value.
    owner: Option<(&'static str, String)>,
}

impl<T: Send + Sync> MongoRepository<T> {
    /// Creates a new repository connected to the given MongoDB instance.
    ///
    /// To share one connection pool between repositories, use [`Db::collection`].
    pub async fn new(uri: &str, db_name: &str, collection_name: &str) -> Result<Self, DbError> {
        Ok(Db::connect(uri, db_name).await?.collection(collection_name))
    }

    pub(super) fn from_collection(collection: Collection<T>) -> Self {
        Self {
            collection,
            owner: None,
        }
    }

    /// Makes it impossible to forget whose items are meant. See [`OwnedRepository`].
    ///
    /// `field` holds the ID of the owner, as a string, under its name in the database.
    pub fn owned_by(self, field: &'static str) -> OwnedRepository<T> {
        OwnedRepository::new(self, field)
    }

    pub(super) fn scoped(&self, field: &'static str, owner: String) -> Self {
        Self {
            collection: self.collection.clone(),
            owner: Some((field, owner)),
        }
    }

    /// Adds the owner to a filter. With `$and`, so the filter cannot replace it.
    fn filter(&self, filter: Document) -> Document {
        match &self.owner {
            Some((field, owner)) => doc! { "$and": [{ *field: owner }, filter] },
            None => filter,
        }
    }

    /// Returns the underlying collection, for queries beyond [`Repository`].
    ///
    /// Reads through it skip the ID conversion.
    pub fn collection(&self) -> &Collection<T> {
        &self.collection
    }

    fn documents(&self) -> Collection<Document> {
        self.collection.clone_with_type()
    }
}

#[async_trait]
impl<T> Repository<T> for MongoRepository<T>
where
    T: Serialize + DeserializeOwned + Send + Sync + 'static,
{
    async fn find_all(&self) -> Result<Vec<T>, DbError> {
        let documents: Vec<Document> = self
            .documents()
            .find(self.filter(doc! {}))
            .await
            .map_err(database_error)?
            .try_collect()
            .await
            .map_err(database_error)?;
        documents.into_iter().map(from_document).collect()
    }

    async fn find_by_id(&self, id: &str) -> Result<Option<T>, DbError> {
        self.documents()
            .find_one(self.filter(doc! { "_id": id_to_bson(id) }))
            .await
            .map_err(database_error)?
            .map(from_document)
            .transpose()
    }

    async fn create(&self, item: &T) -> Result<T, DbError> {
        let mut document = to_document(item)?;
        if !document.contains_key("_id") {
            document.insert("_id", ObjectId::new());
        }
        if let Some((field, owner)) = &self.owner {
            document.insert(*field, owner);
        }
        self.documents()
            .insert_one(&document)
            .await
            .map_err(database_error)?;
        from_document(document)
    }

    async fn update(&self, id: &str, item: &T) -> Result<bool, DbError> {
        let filter = self.filter(doc! { "_id": id_to_bson(id) });
        let mut document = to_document(item)?;
        // IDs are immutable, and `$set` rejects an empty document on older servers.
        document.remove("_id");
        if let Some((field, _)) = &self.owner {
            document.remove(field);
        }
        if document.is_empty() {
            let count = self
                .documents()
                .count_documents(filter)
                .await
                .map_err(database_error)?;
            return Ok(count > 0);
        }
        let result = self
            .documents()
            .update_one(filter, doc! { "$set": document })
            .await
            .map_err(database_error)?;
        Ok(result.matched_count > 0)
    }

    async fn delete(&self, id: &str) -> Result<bool, DbError> {
        let result = self
            .documents()
            .delete_one(self.filter(doc! { "_id": id_to_bson(id) }))
            .await
            .map_err(database_error)?;
        Ok(result.deleted_count > 0)
    }

    async fn find_paginated(
        &self,
        query: &PaginationQuery,
        fields: QueryFields<'_>,
    ) -> Result<PaginatedResponse<T>, DbError> {
        let filter = self.filter(query.to_filter(fields));
        let total = self
            .documents()
            .count_documents(filter.clone())
            .await
            .map_err(database_error)?;
        let documents: Vec<Document> = self
            .documents()
            .find(filter)
            .sort(query.to_sort(fields))
            // MongoDB reads this as a signed integer.
            .skip(query.skip().min(i64::MAX.unsigned_abs()))
            .limit(query.get_limit())
            .await
            .map_err(database_error)?
            .try_collect()
            .await
            .map_err(database_error)?;
        let items = documents
            .into_iter()
            .map(from_document)
            .collect::<Result<_, _>>()?;
        Ok(PaginatedResponse::new(items, total, query))
    }
}
