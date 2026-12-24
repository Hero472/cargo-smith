use async_trait::async_trait;
use futures::TryStreamExt;
use mongodb::{
    Client, Collection,
    bson::{self, Bson, Document, doc, oid::ObjectId},
};
use serde::{Serialize, de::DeserializeOwned};

use crate::common::extractors::pagination::{PaginatedResponse, PaginationQuery, SortDirection};
use crate::database::repository::{DbError, QueryFields, Repository};

/// MongoDB implementation of the [`Repository`] trait.
///
/// Models declare their ID as a plain string, keeping them independent of
/// MongoDB: `#[serde(rename = "_id")] id: Option<String>`. The repository stores
/// it as a native `ObjectId` and converts it back when reading.
#[derive(Clone)]
pub struct MongoRepository<T: Send + Sync> {
    collection: Collection<T>,
}

impl<T: Send + Sync> MongoRepository<T> {
    /// Creates a new repository connected to the given MongoDB instance.
    ///
    /// To share one connection pool between repositories, use [`Db::collection`].
    pub async fn new(uri: &str, db_name: &str, collection_name: &str) -> Result<Self, DbError> {
        Ok(Db::connect(uri, db_name).await?.collection(collection_name))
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
            .find(doc! {})
            .await
            .map_err(database_error)?
            .try_collect()
            .await
            .map_err(database_error)?;
        documents.into_iter().map(from_document).collect()
    }

    async fn find_by_id(&self, id: &str) -> Result<Option<T>, DbError> {
        self.documents()
            .find_one(doc! { "_id": id_to_bson(id) })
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
        self.documents()
            .insert_one(&document)
            .await
            .map_err(database_error)?;
        from_document(document)
    }

    async fn update(&self, id: &str, item: &T) -> Result<bool, DbError> {
        let filter = doc! { "_id": id_to_bson(id) };
        let mut document = to_document(item)?;
        // IDs are immutable, and `$set` rejects an empty document on older servers.
        document.remove("_id");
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
            .delete_one(doc! { "_id": id_to_bson(id) })
            .await
            .map_err(database_error)?;
        Ok(result.deleted_count > 0)
    }

    async fn find_paginated(
        &self,
        query: &PaginationQuery,
        fields: QueryFields<'_>,
    ) -> Result<PaginatedResponse<T>, DbError> {
        let filter = query.to_filter(fields);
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

fn database_error(err: mongodb::error::Error) -> DbError {
    DbError::Database(err.to_string())
}

/// Converts an ID to an `ObjectId` when it looks like one, else keeps the string.
fn id_to_bson(id: &str) -> Bson {
    ObjectId::parse_str(id).map_or_else(|_| Bson::String(id.to_string()), Bson::ObjectId)
}

fn to_document<T: Serialize>(item: &T) -> Result<Document, DbError> {
    let mut document =
        bson::to_document(item).map_err(|e| DbError::Serialization(e.to_string()))?;
    match document.get("_id") {
        Some(Bson::Null) => {
            document.remove("_id");
        }
        Some(Bson::String(id)) => {
            let id = id_to_bson(id);
            document.insert("_id", id);
        }
        _ => {}
    }
    Ok(document)
}

fn from_document<T: DeserializeOwned>(mut document: Document) -> Result<T, DbError> {
    if let Ok(id) = document.get_object_id("_id") {
        document.insert("_id", id.to_hex());
    }
    bson::from_document(document).map_err(|e| DbError::Serialization(e.to_string()))
}

/// MongoDB connection handle. Cloning is cheap and shares the connection pool.
#[derive(Clone)]
pub struct Db {
    pub client: Client,
    pub db_name: String,
}

impl Db {
    /// Creates a client for `uri`.
    ///
    /// Connections are opened on first use, so an unreachable server is
    /// reported by the first query, not here.
    pub async fn connect(uri: &str, db_name: &str) -> Result<Self, DbError> {
        let client = Client::with_uri_str(uri)
            .await
            .map_err(|e| DbError::Connection(e.to_string()))?;
        Ok(Self {
            client,
            db_name: db_name.to_string(),
        })
    }

    /// Creates a repository for the given collection name.
    pub fn collection<T: Send + Sync>(&self, name: &str) -> MongoRepository<T> {
        MongoRepository {
            collection: self.client.database(&self.db_name).collection(name),
        }
    }

    pub async fn start_transaction(&self) -> Result<mongodb::ClientSession, DbError> {
        let mut session = self.client.start_session().await.map_err(database_error)?;
        session.start_transaction().await.map_err(database_error)?;
        Ok(session)
    }

    pub async fn commit_transaction(
        &self,
        mut session: mongodb::ClientSession,
    ) -> Result<(), DbError> {
        session.commit_transaction().await.map_err(database_error)
    }

    pub async fn abort_transaction(
        &self,
        mut session: mongodb::ClientSession,
    ) -> Result<(), DbError> {
        session.abort_transaction().await.map_err(database_error)
    }
}

/// Converts pagination queries into MongoDB filters and sort documents.
pub trait MongoPaginationExt {
    fn to_filter(&self, fields: QueryFields<'_>) -> Document;
    fn to_sort(&self, fields: QueryFields<'_>) -> Document;
}

impl MongoPaginationExt for PaginationQuery {
    fn to_filter(&self, fields: QueryFields<'_>) -> Document {
        let mut filter = doc! {};

        if let Some(query) = self.q.as_deref().filter(|q| !q.is_empty()) {
            let pattern = escape_regex(query);
            let matches: Vec<Document> = fields
                .search
                .iter()
                .map(|&field| doc! { field: { "$regex": &pattern, "$options": "i" } })
                .collect();
            if !matches.is_empty() {
                filter.insert("$or", matches);
            }
        }

        for (key, value) in &self.filters {
            if fields.filter.contains(&key.as_str()) {
                filter.insert(key, doc! { "$in": filter_values(value) });
            }
        }

        filter
    }

    fn to_sort(&self, fields: QueryFields<'_>) -> Document {
        let field = self
            .sort_by
            .as_deref()
            .filter(|field| fields.sort.contains(field))
            .unwrap_or("_id");
        let order = self.sort_order.unwrap_or(SortDirection::Desc).to_int();
        doc! { field: order }
    }
}

/// Query strings carry no types, so match the text and what it parses as.
fn filter_values(value: &str) -> Vec<Bson> {
    let mut values = vec![Bson::String(value.to_string())];
    if let Ok(b) = value.parse::<bool>() {
        values.push(Bson::Boolean(b));
    } else if let Ok(i) = value.parse::<i64>() {
        values.push(Bson::Int64(i));
    } else if let Some(f) = value.parse::<f64>().ok().filter(|f| f.is_finite()) {
        values.push(Bson::Double(f));
    } else if let Ok(id) = ObjectId::parse_str(value) {
        values.push(Bson::ObjectId(id));
    }
    values
}

/// Escapes regex metacharacters, so searches are literal and cannot be slow patterns.
fn escape_regex(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if r"\.+*?()|[]{}^$#-&~/".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Serialize, Deserialize)]
    struct Item<Id> {
        #[serde(rename = "_id")]
        id: Option<Id>,
    }

    const FIELDS: QueryFields = QueryFields {
        search: &["name"],
        filter: &["status"],
        sort: &["name"],
    };

    #[test]
    fn ids_are_object_ids_in_mongo_and_strings_in_models() {
        let id = ObjectId::new();
        let item: Item<String> = from_document(doc! { "_id": id }).unwrap();
        assert_eq!(item.id, Some(id.to_hex()));
        assert_eq!(to_document(&item).unwrap(), doc! { "_id": id });

        let native: Item<ObjectId> = from_document(doc! { "_id": id }).unwrap();
        assert_eq!(native.id, Some(id));

        let new = Item::<String> { id: None };
        assert_eq!(to_document(&new).unwrap(), doc! {});
        assert_eq!(id_to_bson("slug"), Bson::String("slug".into()));
    }

    #[test]
    fn ignores_fields_that_are_not_allowed() {
        let mut query = PaginationQuery::default();
        query.filters.insert("$where".into(), "sleep(5000)".into());
        query.filters.insert("password".into(), "x".into());
        query.filters.insert("status".into(), "7".into());
        query.sort_by = Some("password".into());

        assert_eq!(
            query.to_filter(FIELDS),
            doc! { "status": { "$in": ["7", 7_i64] } }
        );
        assert_eq!(query.to_sort(FIELDS), doc! { "_id": -1 });
        assert_eq!(query.to_filter(QueryFields::default()), doc! {});
    }

    #[test]
    fn search_text_is_literal() {
        let query = PaginationQuery {
            q: Some("(a+)+$".into()),
            ..Default::default()
        };
        assert_eq!(
            query.to_filter(FIELDS),
            doc! { "$or": [{ "name": { "$regex": r"\(a\+\)\+\$", "$options": "i" } }] }
        );
    }
}
