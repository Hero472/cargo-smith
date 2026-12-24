//! Database-agnostic pagination types.

use serde::{Deserialize, Deserializer, Serialize, de::Error};
use std::collections::HashMap;
use std::str::FromStr;

/// Sort direction for paginated queries.
#[derive(Deserialize, Serialize, Debug, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SortDirection {
    Asc,
    #[default]
    Desc,
}

impl SortDirection {
    pub fn to_int(&self) -> i32 {
        match self {
            Self::Asc => 1,
            Self::Desc => -1,
        }
    }
}

/// Query parameters for paginated, filtered, and sorted list endpoints.
#[derive(Deserialize, Debug, Default)]
pub struct PaginationQuery {
    #[serde(default, deserialize_with = "number")]
    pub page: Option<u64>,
    #[serde(default, deserialize_with = "number")]
    pub limit: Option<i64>,
    pub sort_by: Option<String>,
    pub sort_order: Option<SortDirection>,
    /// The search term (e.g., ?q=john)
    pub q: Option<String>,
    /// Captures anything else (e.g., ?status=active). Client-controlled:
    /// check the keys before putting them in a database query.
    #[serde(flatten)]
    pub filters: HashMap<String, String>,
}

/// Parses numbers that arrive as strings: `serde(flatten)` stops query-string
/// deserializers from doing it themselves.
fn number<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: FromStr,
    T::Err: std::fmt::Display,
{
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::String(s) if s.is_empty() => Ok(None),
        serde_json::Value::String(s) => s.parse().map(Some).map_err(D::Error::custom),
        other => other
            .to_string()
            .parse()
            .map(Some)
            .map_err(D::Error::custom),
    }
}

impl PaginationQuery {
    pub fn get_page(&self) -> u64 {
        self.page.unwrap_or(1).max(1)
    }
    pub fn get_limit(&self) -> i64 {
        self.limit.unwrap_or(10).clamp(1, 100)
    }
    pub fn skip(&self) -> u64 {
        (self.get_page() - 1).saturating_mul(self.get_limit().unsigned_abs())
    }
}

/// Metadata about a paginated result set.
#[derive(Serialize)]
pub struct PaginationMeta {
    pub total: u64,
    pub page: u64,
    pub limit: i64,
    pub total_pages: u64,
    pub has_next: bool,
}

/// Paginated response envelope with items and metadata.
#[derive(Serialize)]
pub struct PaginatedResponse<T> {
    pub items: Vec<T>,
    pub meta: PaginationMeta,
}

impl<T> PaginatedResponse<T> {
    pub fn new(items: Vec<T>, total: u64, query: &PaginationQuery) -> Self {
        let limit = query.get_limit();
        let page = query.get_page();
        let limit_u64 = limit.unsigned_abs();
        let total_pages = total.div_ceil(limit_u64);

        Self {
            items,
            meta: PaginationMeta {
                total,
                page,
                limit,
                total_pages,
                has_next: page < total_pages,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::web::Query;

    fn parse(query: &str) -> PaginationQuery {
        Query::<PaginationQuery>::from_query(query)
            .unwrap()
            .into_inner()
    }

    #[test]
    fn parses_query_strings() {
        let q = parse("page=3&limit=20&sort_by=name&sort_order=asc&q=ana&status=active");
        assert_eq!((q.get_page(), q.get_limit(), q.skip()), (3, 20, 40));
        assert_eq!(q.sort_order, Some(SortDirection::Asc));
        assert_eq!(q.filters["status"], "active");
        assert!(Query::<PaginationQuery>::from_query("page=abc").is_err());
    }

    #[test]
    fn clamps_and_does_not_overflow() {
        let q = parse("limit=100000&page=18446744073709551615");
        assert_eq!(q.get_limit(), 100);
        assert_eq!(q.skip(), u64::MAX);
        assert_eq!(parse("limit=-5&page=0").skip(), 0);
    }

    #[test]
    fn computes_page_metadata() {
        let page = PaginatedResponse::new(vec![1], 21, &parse("page=2&limit=10"));
        assert_eq!(page.meta.total_pages, 3);
        assert!(page.meta.has_next);
    }
}
