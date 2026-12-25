/// Who confirms the identity of a user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ProviderKind {
    Google,
    GitHub,
    Discord,
    /// One that you added, such as `Custom("gitlab")`. See [`Provider`](crate::Provider).
    Custom(&'static str),
}

impl ProviderKind {
    /// The name in addresses and in the database, such as `"google"`.
    ///
    /// To get a kind from a name, use
    /// [`Accounts::find_provider`](crate::Accounts::find_provider).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::GitHub => "github",
            Self::Discord => "discord",
            Self::Custom(name) => name,
        }
    }
}
