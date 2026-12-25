//! Logging in with an account from another provider, such as Google.

mod connect;
#[cfg(feature = "oauth")]
pub mod discord;
#[cfg(feature = "oauth")]
pub mod github;
#[cfg(feature = "oauth")]
pub mod google;
pub mod kind;
pub mod login;
#[cfg(feature = "oauth")]
pub mod oauth_client;
pub mod provider;

#[cfg(feature = "oauth")]
pub use discord::Discord;
#[cfg(feature = "oauth")]
pub use github::GitHub;
#[cfg(feature = "oauth")]
pub use google::Google;
pub use kind::ProviderKind;
pub use login::{ProviderAnswer, ProviderLogin, ProviderOutcome, ProviderStart};
#[cfg(feature = "oauth")]
pub use oauth_client::{OAuthClient, OAuthSettings};
pub(crate) use provider::ProviderSettings;
pub use provider::{LoginRequest, Provider, ProviderError, ProviderUser};

#[cfg(all(test, feature = "oauth"))]
mod http_tests;
#[cfg(test)]
pub(crate) mod test_utils;
