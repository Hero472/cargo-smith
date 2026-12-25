//! Database abstractions (repository trait, MongoDB implementation).

pub mod mongo;
pub mod repository;

pub use mongo::MongoTeams;
pub use mongo::{Db, MongoRepository, MongoSessions, MongoUsers, MongoVerifications};
pub use mongo::{OwnedItems, OwnedRepository};
pub use repository::{DbError, QueryFields, Repository};
