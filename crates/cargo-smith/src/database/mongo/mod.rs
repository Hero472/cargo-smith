//! MongoDB: connection, repository, and storage for users and logins.

use mongodb::{Collection, IndexModel, bson, error::Error, options::IndexOptions};
use smith_auth::StoreError;

use super::DbError;

pub mod db;
mod documents;
pub mod identities;
pub mod owned;
pub mod pagination;
pub mod repository;
pub mod sessions;
pub mod teams;
pub mod two_factor;
pub mod users;
pub mod verifications;

pub use db::Db;
pub use identities::MongoIdentities;
pub use owned::{OwnedItems, OwnedRepository};
pub use pagination::MongoPaginationExt;
pub use repository::MongoRepository;
pub use sessions::MongoSessions;
pub use teams::MongoTeams;
pub use two_factor::MongoTwoFactor;
pub use users::MongoUsers;
pub use verifications::MongoVerifications;

/// The code of the error when a unique index is violated.
const DUPLICATE_KEY: i32 = 11000;

fn database_error(err: Error) -> DbError {
    DbError::Database(err.to_string())
}

fn store_error(err: Error) -> StoreError {
    StoreError::Other(err.to_string())
}

async fn create_index<T: Send + Sync>(
    collection: &Collection<T>,
    keys: bson::Document,
    options: IndexOptions,
) -> Result<(), DbError> {
    let index = IndexModel::builder().keys(keys).options(options).build();
    let result = collection.create_index(index).await;
    result.map(|_| ()).map_err(database_error)
}
