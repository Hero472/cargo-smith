use mongodb::Client;

use super::{MongoRepository, database_error};
use crate::database::DbError;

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
        MongoRepository::from_collection(self.client.database(&self.db_name).collection(name))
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
