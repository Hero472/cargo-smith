use std::time::SystemTime;

use super::database::Database;
use super::values::params;
use crate::stores::StoreError;

const SCHEMA: &str = include_str!("schema.sql");

/// Every store, in PostgreSQL, SQLite or Turso. Needs the feature with that name.
///
/// ```
/// # #[cfg(feature = "sqlite")]
/// # async fn example(mailer: impl smith_auth::Mailer) -> Result<(), Box<dyn std::error::Error>> {
/// use smith_auth::sqlx::SqlitePool;
/// use smith_auth::{Accounts, SqlStore};
///
/// let pool = SqlitePool::connect("sqlite://app.db?mode=rwc").await?;
/// let store = SqlStore::sqlite(pool).await?;
///
/// let accounts = Accounts::builder(store.clone(), store.clone()).with_email(store, mailer).build()?;
/// # Ok(())
/// # }
/// ```
///
/// Opening it creates its tables if they do not exist. Their names start with `auth_`, so they
/// fit into a database that you already have. Times are milliseconds since 1970.
///
/// Cloning is cheap: clones share the same connections.
#[derive(Clone)]
pub struct SqlStore {
    pub(super) db: Database,
}

impl SqlStore {
    /// Uses your connections to PostgreSQL.
    #[cfg(feature = "postgres")]
    pub async fn postgres(pool: sqlx::PgPool) -> Result<Self, StoreError> {
        Self::open(Database::Postgres(pool)).await
    }

    /// Uses your connections to SQLite.
    #[cfg(feature = "sqlite")]
    pub async fn sqlite(pool: sqlx::SqlitePool) -> Result<Self, StoreError> {
        Self::open(Database::Sqlite(pool)).await
    }

    /// Uses a database at Turso, or your own libSQL server. Take the address and the token from
    /// `turso db show my-app --url` and `turso db tokens create my-app`.
    ///
    /// ```no_run
    /// # async fn example(token: String) -> Result<(), smith_auth::StoreError> {
    /// use smith_auth::SqlStore;
    ///
    /// let store = SqlStore::turso("libsql://my-app-ana.turso.io", &token).await?;
    /// # Ok(())
    /// # }
    /// ```
    #[cfg(feature = "turso")]
    pub async fn turso(url: &str, token: &str) -> Result<Self, StoreError> {
        Self::open(Database::Turso(super::turso::Turso::new(url, token)?)).await
    }

    async fn open(db: Database) -> Result<Self, StoreError> {
        db.create_tables(SCHEMA).await?;
        Ok(Self { db })
    }

    /// Nothing else would ever remove them. Failing does not matter: the next one tries again.
    pub(super) async fn delete_expired(&self, table: &str) {
        let sql = format!("DELETE FROM {table} WHERE expires_at <= $1");
        if let Err(e) = self.db.execute(&sql, params![SystemTime::now()]).await {
            tracing::warn!("could not delete expired rows of {table}: {e}");
        }
    }
}
