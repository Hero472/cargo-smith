//! Helpers for request bodies.

use serde::{Deserialize, Deserializer};

/// Tells `null` apart from a field that was not sent.
///
/// A missing field gives `None`, `null` gives `Some(None)`. Used by generated
/// update requests, where `null` clears an optional field.
///
/// ```
/// #[derive(serde::Deserialize)]
/// struct Update {
///     #[serde(default, deserialize_with = "cargo_smith::nullable")]
///     notes: Option<Option<String>>,
/// }
///
/// let notes = |json| serde_json::from_str::<Update>(json).unwrap().notes;
/// assert_eq!(notes("{}"), None);
/// assert_eq!(notes(r#"{"notes": null}"#), Some(None));
/// ```
pub fn nullable<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer).map(Some)
}
