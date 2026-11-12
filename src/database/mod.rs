//! Database abstractions (repository trait, MongoDB implementation, transactions).

pub mod repository;
pub mod mongo;

pub use repository::{DbError, Repository};
pub use mongo::{Db, MongoRepository};