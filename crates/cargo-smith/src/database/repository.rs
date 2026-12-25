use async_trait::async_trait;
use serde::{Serialize, de::DeserializeOwned};
use smith_auth::AuthError;
use thiserror::Error;

use crate::common::extractors::pagination::{PaginatedResponse, PaginationQuery};

/// Errors that can occur during database operations.
///
/// Backend-agnostic: MongoDB, PostgreSQL, or any other implementation
/// converts its native errors into this type.
#[derive(Debug, Error)]
pub enum DbError {
    #[error("connection error: {0}")]
    Connection(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid id: {0}")]
    InvalidId(String),
    #[error("database error: {0}")]
    Database(String),
    #[error("serialization error: {0}")]
    Serialization(String),
}

/// So that `?` works in [`TokenData::load`](smith_auth::TokenData::load) and similar.
impl From<DbError> for AuthError {
    fn from(err: DbError) -> Self {
        Self::Internal(err.to_string())
    }
}

/// The fields clients may use in a paginated query.
///
/// Query parameters are untrusted, so anything not listed here is ignored.
/// The default allows nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct QueryFields<'a> {
    /// Text fields matched against `?q=`.
    pub search: &'a [&'a str],
    /// Fields accepted as filters, e.g. `?status=active`.
    pub filter: &'a [&'a str],
    /// Fields accepted in `?sort_by=`.
    pub sort: &'a [&'a str],
}

/// A backend-agnostic repository for CRUD operations.
///
/// Implement this trait for any database backend (MongoDB, PostgreSQL, SQLite,
/// in-memory, etc.) to make service code database-agnostic.
///
/// # Object safety
///
/// This trait is object-safe: `dyn Repository<T>` can be used with
/// Actix Web's `web::Data` for dependency injection.
#[async_trait]
pub trait Repository<T>: Send + Sync
where
    T: Serialize + DeserializeOwned + Send + Sync + 'static,
{
    /// Returns all items.
    async fn find_all(&self) -> Result<Vec<T>, DbError>;

    /// Finds an item by its ID.
    async fn find_by_id(&self, id: &str) -> Result<Option<T>, DbError>;

    /// Inserts a new item and returns it as stored, including its generated ID.
    async fn create(&self, item: &T) -> Result<T, DbError>;

    /// Updates an existing item by ID. Returns `false` if it does not exist.
    async fn update(&self, id: &str, item: &T) -> Result<bool, DbError>;

    /// Deletes an item by ID. Returns `false` if it does not exist.
    async fn delete(&self, id: &str) -> Result<bool, DbError>;

    /// Returns a paginated list of items matching the query.
    async fn find_paginated(
        &self,
        query: &PaginationQuery,
        fields: QueryFields<'_>,
    ) -> Result<PaginatedResponse<T>, DbError>;
}
