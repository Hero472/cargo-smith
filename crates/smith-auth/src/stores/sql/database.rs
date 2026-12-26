//! Runs queries. The only part that differs between databases.

#[cfg(any(feature = "postgres", feature = "sqlite"))]
use sqlx::{Column, Row as _, TypeInfo, ValueRef};

use super::values::{Row, Value};
use crate::stores::StoreError;

#[derive(Clone)]
pub enum Database {
    #[cfg(feature = "postgres")]
    Postgres(sqlx::PgPool),
    #[cfg(feature = "sqlite")]
    Sqlite(sqlx::SqlitePool),
    #[cfg(feature = "turso")]
    Turso(super::turso::Turso),
}

/// Runs a query of `sqlx` with its parameters.
#[cfg(any(feature = "postgres", feature = "sqlite"))]
macro_rules! bind {
    ($sql:expr, $params:expr) => {
        $params
            .into_iter()
            .fold(sqlx::query($sql), |query, value| match value {
                Value::Text(text) => query.bind(text),
                Value::Int(number) => query.bind(number),
            })
    };
}

/// Reads the rows of `sqlx`. There are only texts and numbers of 64 bits in the tables.
#[cfg(any(feature = "postgres", feature = "sqlite"))]
macro_rules! rows {
    ($rows:expr) => {
        $rows
            .iter()
            .map(|row| {
                let columns = row.columns().iter().map(|column| {
                    let i = column.ordinal();
                    let raw = row.try_get_raw(i)?;
                    if raw.is_null() {
                        return Ok(Value::Text(None));
                    }
                    let is_int = matches!(raw.type_info().name(), "INT8" | "INTEGER");
                    if is_int {
                        row.try_get(i).map(Value::Int)
                    } else {
                        row.try_get(i).map(Value::Text)
                    }
                });
                columns.collect::<Result<_, sqlx::Error>>().map(Row::new)
            })
            .collect::<Result<Vec<Row>, sqlx::Error>>()
            .map_err(store_error)
    };
}

impl Database {
    /// Changes something, and returns how many rows. Parameters are `$1`, `$2` and so on.
    pub async fn execute(&self, sql: &str, params: Vec<Value>) -> Result<u64, StoreError> {
        match self {
            #[cfg(feature = "postgres")]
            Self::Postgres(pool) => {
                let done = bind!(sql, params).execute(pool).await;
                Ok(done.map_err(store_error)?.rows_affected())
            }
            #[cfg(feature = "sqlite")]
            Self::Sqlite(pool) => {
                let done = bind!(&numbered(sql), params).execute(pool).await;
                Ok(done.map_err(store_error)?.rows_affected())
            }
            #[cfg(feature = "turso")]
            Self::Turso(turso) => turso.execute(&numbered(sql), params).await,
        }
    }

    /// Like [`execute`](Self::execute), and returns the rows.
    pub async fn query(&self, sql: &str, params: Vec<Value>) -> Result<Vec<Row>, StoreError> {
        match self {
            #[cfg(feature = "postgres")]
            Self::Postgres(pool) => {
                let rows = bind!(sql, params).fetch_all(pool).await;
                rows!(rows.map_err(store_error)?)
            }
            #[cfg(feature = "sqlite")]
            Self::Sqlite(pool) => {
                let rows = bind!(&numbered(sql), params).fetch_all(pool).await;
                rows!(rows.map_err(store_error)?)
            }
            #[cfg(feature = "turso")]
            Self::Turso(turso) => turso.query(&numbered(sql), params).await,
        }
    }

    pub async fn query_one(
        &self,
        sql: &str,
        params: Vec<Value>,
    ) -> Result<Option<Row>, StoreError> {
        Ok(self.query(sql, params).await?.into_iter().next())
    }

    pub async fn create_tables(&self, schema: &str) -> Result<(), StoreError> {
        match self {
            #[cfg(feature = "postgres")]
            Self::Postgres(pool) => {
                // Servers that start together would get in each other's way. The lock ends with
                // the script, which PostgreSQL runs as one transaction.
                let script = format!("SELECT pg_advisory_xact_lock(7305808869229538664);{schema}");
                sqlx::raw_sql(&script)
                    .execute(pool)
                    .await
                    .map_err(store_error)?;
            }
            #[cfg(feature = "sqlite")]
            Self::Sqlite(pool) => {
                sqlx::raw_sql(schema)
                    .execute(pool)
                    .await
                    .map_err(store_error)?;
            }
            #[cfg(feature = "turso")]
            Self::Turso(turso) => turso.execute_script(schema).await?,
        }
        Ok(())
    }
}

/// SQLite would treat `$1` as a name. `?1` is its number.
#[cfg(any(feature = "sqlite", feature = "turso"))]
fn numbered(sql: &str) -> String {
    sql.replace('$', "?")
}

/// Recognizes a taken username or email. The message names the index in PostgreSQL, and the
/// column in the others, but never the value.
pub fn store_error(err: impl std::fmt::Display) -> StoreError {
    let text = err.to_string();
    let mentions = |name: &str| {
        text.contains(&format!("\"auth_users_{name}\""))
            || text.contains(&format!("UNIQUE constraint failed: auth_users.{name}"))
    };
    if mentions("username") {
        StoreError::DuplicateUsername
    } else if mentions("email") {
        StoreError::DuplicateEmail
    } else {
        StoreError::Other(text)
    }
}
