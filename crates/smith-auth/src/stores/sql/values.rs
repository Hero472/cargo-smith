//! What goes into a query and comes out of it, the same for every database.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::stores::StoreError;

/// Text or a number, or `NULL` for a column of that type.
#[derive(Debug, Clone)]
pub enum Value {
    Text(Option<String>),
    Int(Option<i64>),
}

/// The parameters of a query, in order.
macro_rules! params {
    ($($value:expr),* $(,)?) => {
        vec![$($crate::stores::sql::values::Value::from($value)),*]
    };
}
pub(super) use params;

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::Text(Some(text.to_string()))
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Self::Text(Some(text))
    }
}

impl From<Option<String>> for Value {
    fn from(text: Option<String>) -> Self {
        Self::Text(text)
    }
}

impl From<u64> for Value {
    fn from(number: u64) -> Self {
        Self::Int(Some(i64::try_from(number).unwrap_or(i64::MAX)))
    }
}

impl From<Option<u64>> for Value {
    fn from(number: Option<u64>) -> Self {
        number.map_or(Self::Int(None), Self::from)
    }
}

impl From<SystemTime> for Value {
    fn from(time: SystemTime) -> Self {
        let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
        Self::Int(Some(i64::try_from(since.as_millis()).unwrap_or(i64::MAX)))
    }
}

impl From<Option<SystemTime>> for Value {
    fn from(time: Option<SystemTime>) -> Self {
        time.map_or(Self::Int(None), Self::from)
    }
}

/// A row that is read column by column, in the order of the query.
pub struct Row(std::vec::IntoIter<Value>);

impl Row {
    pub fn new(values: Vec<Value>) -> Self {
        Self(values.into_iter())
    }

    pub fn maybe_text(&mut self) -> Result<Option<String>, StoreError> {
        match self.0.next() {
            Some(Value::Text(text)) => Ok(text),
            Some(Value::Int(None)) => Ok(None),
            _ => Err(unexpected()),
        }
    }

    pub fn text(&mut self) -> Result<String, StoreError> {
        self.maybe_text()?.ok_or_else(unexpected)
    }

    pub fn maybe_number(&mut self) -> Result<Option<u64>, StoreError> {
        match self.0.next() {
            Some(Value::Int(Some(number))) => {
                u64::try_from(number).map(Some).map_err(|_| unexpected())
            }
            Some(Value::Int(None) | Value::Text(None)) => Ok(None),
            _ => Err(unexpected()),
        }
    }

    pub fn number(&mut self) -> Result<u64, StoreError> {
        self.maybe_number()?.ok_or_else(unexpected)
    }

    pub fn maybe_time(&mut self) -> Result<Option<SystemTime>, StoreError> {
        let time = self.maybe_number()?;
        Ok(time.map(|millis| UNIX_EPOCH + Duration::from_millis(millis)))
    }

    pub fn time(&mut self) -> Result<SystemTime, StoreError> {
        self.maybe_time()?.ok_or_else(unexpected)
    }
}

pub fn unexpected() -> StoreError {
    StoreError::Other("unexpected value in the database".into())
}
