//! Actix Web extractors (pagination, validation).

pub mod pagination;
pub mod validated;

pub use pagination::{PaginatedResponse, PaginationQuery};
pub use validated::ValidatedJson;
