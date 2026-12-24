use serde::{Deserialize, Serialize};
use validator::Validate;

{{note}}#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct {{type}} {
    #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
{{model_fields}}}

#[derive(Debug, Deserialize, Validate)]
pub struct Create{{type}} {
{{create_fields}}}

/// Fields left out of the request keep their value. `null` clears optional ones.
#[derive(Debug, Deserialize, Validate)]
pub struct Update{{type}} {
{{update_fields}}}
