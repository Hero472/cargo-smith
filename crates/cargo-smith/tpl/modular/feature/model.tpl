use serde::{Deserialize, Serialize};
use validator::Validate;

// `name` is an example field: add yours here and in `service.rs`.

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct {{type}} {
    #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
}

#[derive(Debug, Deserialize, Validate)]
pub struct Create{{type}} {
    #[validate(length(min = 1))]
    pub name: String,
}

/// Fields left out of the request keep their value.
#[derive(Debug, Deserialize, Validate)]
pub struct Update{{type}} {
    #[validate(length(min = 1))]
    pub name: Option<String>,
}
