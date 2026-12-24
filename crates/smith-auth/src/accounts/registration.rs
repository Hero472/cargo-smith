use serde::Deserialize;

/// What someone provides to get an account.
///
/// It has no role, so a request body can safely be read into it. Not printable
/// with `{:?}`, because it holds the password.
#[derive(Clone, Deserialize)]
pub struct Registration {
    pub username: String,
    pub email: Option<String>,
    pub password: String,
}
