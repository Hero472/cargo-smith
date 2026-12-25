//! Items that belong to someone, such as a user or a company.

use async_trait::async_trait;
use serde::{Serialize, de::DeserializeOwned};

use super::MongoRepository;
use crate::common::extractors::pagination::{PaginatedResponse, PaginationQuery};
use crate::database::{DbError, QueryFields, Repository};

/// A repository that cannot be used without saying whose items are meant.
///
/// ```no_run
/// # use serde::{Deserialize, Serialize};
/// use cargo_smith::{Db, DbError, Repository, RequireAuth};
///
/// #[derive(Serialize, Deserialize)]
/// struct Post {
///     #[serde(rename = "_id")]
///     id: Option<String>,
///     author_id: String,
///     text: String,
/// }
///
/// # async fn example(db: Db, guard: RequireAuth) -> Result<(), DbError> {
/// let posts = db.collection::<Post>("posts").owned_by("author_id");
/// let mine = posts.of(&guard.id).find_all().await?;
/// # Ok(())
/// # }
/// ```
///
/// Forgetting [`of`](Self::of) does not compile:
///
/// ```compile_fail,E0599
/// # use serde::{Deserialize, Serialize};
/// # use cargo_smith::{Db, Repository};
/// # #[derive(Serialize, Deserialize)]
/// # struct Post { author_id: String }
/// # async fn example(db: Db) {
/// let posts = db.collection::<Post>("posts").owned_by("author_id");
/// posts.find_all().await;
/// # }
/// ```
pub struct OwnedRepository<T: Send + Sync> {
    items: MongoRepository<T>,
    field: &'static str,
}

impl<T: Send + Sync> OwnedRepository<T> {
    pub(super) fn new(items: MongoRepository<T>, field: &'static str) -> Self {
        Self { items, field }
    }

    /// The items of one owner. All others seem not to exist.
    ///
    /// Take the ID from the logged-in user, never from the request.
    pub fn of(&self, owner: impl Into<String>) -> OwnedItems<T> {
        OwnedItems(self.items.scoped(self.field, owner.into()))
    }

    /// The items of everyone, for example for administrators.
    pub fn all_owners(&self) -> &MongoRepository<T> {
        &self.items
    }
}

/// The items of one owner, from [`OwnedRepository::of`].
///
/// New items get this owner, whatever they contain, and updates never change it.
pub struct OwnedItems<T: Send + Sync>(MongoRepository<T>);

#[async_trait]
impl<T> Repository<T> for OwnedItems<T>
where
    T: Serialize + DeserializeOwned + Send + Sync + 'static,
{
    async fn find_all(&self) -> Result<Vec<T>, DbError> {
        self.0.find_all().await
    }

    async fn find_by_id(&self, id: &str) -> Result<Option<T>, DbError> {
        self.0.find_by_id(id).await
    }

    async fn create(&self, item: &T) -> Result<T, DbError> {
        self.0.create(item).await
    }

    async fn update(&self, id: &str, item: &T) -> Result<bool, DbError> {
        self.0.update(id, item).await
    }

    async fn delete(&self, id: &str) -> Result<bool, DbError> {
        self.0.delete(id).await
    }

    async fn find_paginated(
        &self,
        query: &PaginationQuery,
        fields: QueryFields<'_>,
    ) -> Result<PaginatedResponse<T>, DbError> {
        self.0.find_paginated(query, fields).await
    }
}
