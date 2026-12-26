use serde::Deserialize;
use serde_json::Value;

/// What someone provides to get an account.
///
/// It has no role, so a request body can safely be read into it. Not printable
/// with `{:?}`, because it holds the password.
#[derive(Clone, Default, Deserialize)]
pub struct Registration {
    /// Can be left out if [`username_required`](crate::AccountsConfig::username_required)
    /// is off.
    pub username: Option<String>,
    /// Can be left out if [`email_required`](crate::AccountsConfig::email_required)
    /// is off.
    pub email: Option<String>,
    pub password: String,
    /// What your [`UserData`](crate::UserData) asks for. Ignored without it.
    pub profile: Option<Value>,
}
