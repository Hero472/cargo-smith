//! Turns pagination queries into MongoDB filters.

use mongodb::bson::{Bson, Document, doc, oid::ObjectId};

use crate::common::extractors::pagination::{PaginationQuery, SortDirection};
use crate::database::QueryFields;

/// Converts pagination queries into MongoDB filters and sort documents.
pub trait MongoPaginationExt {
    fn to_filter(&self, fields: QueryFields<'_>) -> Document;
    fn to_sort(&self, fields: QueryFields<'_>) -> Document;
}

impl MongoPaginationExt for PaginationQuery {
    fn to_filter(&self, fields: QueryFields<'_>) -> Document {
        let mut filter = doc! {};

        if let Some(query) = self.q.as_deref().filter(|q| !q.is_empty()) {
            let pattern = escape_regex(query);
            let matches: Vec<Document> = fields
                .search
                .iter()
                .map(|&field| doc! { field: { "$regex": &pattern, "$options": "i" } })
                .collect();
            if !matches.is_empty() {
                filter.insert("$or", matches);
            }
        }

        for (key, value) in &self.filters {
            if fields.filter.contains(&key.as_str()) {
                filter.insert(key, doc! { "$in": filter_values(value) });
            }
        }

        filter
    }

    fn to_sort(&self, fields: QueryFields<'_>) -> Document {
        let field = self
            .sort_by
            .as_deref()
            .filter(|field| fields.sort.contains(field))
            .unwrap_or("_id");
        let order = self.sort_order.unwrap_or(SortDirection::Desc).to_int();
        doc! { field: order }
    }
}

/// Query strings carry no types, so match the text and what it parses as.
fn filter_values(value: &str) -> Vec<Bson> {
    let mut values = vec![Bson::String(value.to_string())];
    if let Ok(b) = value.parse::<bool>() {
        values.push(Bson::Boolean(b));
    } else if let Ok(i) = value.parse::<i64>() {
        values.push(Bson::Int64(i));
    } else if let Some(f) = value.parse::<f64>().ok().filter(|f| f.is_finite()) {
        values.push(Bson::Double(f));
    } else if let Ok(id) = ObjectId::parse_str(value) {
        values.push(Bson::ObjectId(id));
    }
    values
}

/// Escapes regex metacharacters, so searches are literal and cannot be slow patterns.
fn escape_regex(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if r"\.+*?()|[]{}^$#-&~/".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIELDS: QueryFields = QueryFields {
        search: &["name"],
        filter: &["status"],
        sort: &["name"],
    };

    #[test]
    fn ignores_fields_that_are_not_allowed() {
        let mut query = PaginationQuery::default();
        query.filters.insert("$where".into(), "sleep(5000)".into());
        query.filters.insert("password".into(), "x".into());
        query.filters.insert("status".into(), "7".into());
        query.sort_by = Some("password".into());

        assert_eq!(
            query.to_filter(FIELDS),
            doc! { "status": { "$in": ["7", 7_i64] } }
        );
        assert_eq!(query.to_sort(FIELDS), doc! { "_id": -1 });
        assert_eq!(query.to_filter(QueryFields::default()), doc! {});
    }

    #[test]
    fn search_text_is_literal() {
        let query = PaginationQuery {
            q: Some("(a+)+$".into()),
            ..Default::default()
        };
        assert_eq!(
            query.to_filter(FIELDS),
            doc! { "$or": [{ "name": { "$regex": r"\(a\+\)\+\$", "$options": "i" } }] }
        );
    }
}
