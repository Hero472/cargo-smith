//! Database abstractions: the repository trait and its MongoDB implementation.

pub mod mongo;
pub mod repository;

pub use mongo::{Db, MongoRepository};
pub use repository::{DbError, QueryFields, Repository};
