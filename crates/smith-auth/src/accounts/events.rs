//! Tells the app what happened.

use async_trait::async_trait;

use super::Accounts;
use crate::stores::UserRecord;

/// Something that happened to an account.
#[derive(Clone)]
#[non_exhaustive]
pub enum Event {
    /// Someone has an account now: they registered, came from a provider, accepted their
    /// invitation, or you created them.
    Registered(UserRecord),
    /// Someone logged in on one device. Also right after they registered or changed their
    /// password.
    LoggedIn(UserRecord),
    /// Someone chose a new password, also after forgetting the old one.
    PasswordChanged(UserRecord),
    /// Someone was blocked. The user has the reason, and until when.
    Blocked(UserRecord),
    /// An account was deleted. With its ID, because the rest is gone.
    Deleted(String),
}

/// Does something of your own whenever something happens to an account, such as keeping a
/// history. Turn it on with [`Accounts::with_events`].
///
/// ```
/// use smith_auth::{Event, Events};
///
/// struct MyEvents; // with your database
///
/// #[async_trait::async_trait]
/// impl Events for MyEvents {
///     async fn on_event(&self, event: Event) {
///         match event {
///             Event::Registered(user) => println!("create the first board of {}", user.id),
///             Event::Deleted(user_id) => println!("delete the files of {user_id}"),
///             _ => {}
///         }
///     }
/// }
/// ```
///
/// It happened already, so you cannot prevent it here. **The user waits until you are
/// done**, so that everything is ready for them. Start slow work in a task of its own.
///
/// If the server stops in the middle, an event can get lost.
#[async_trait]
pub trait Events: Send + Sync + 'static {
    async fn on_event(&self, event: Event);
}

impl Accounts {
    pub(crate) async fn tell(&self, event: Event) {
        if let Some(events) = &self.events {
            events.on_event(event).await;
        }
    }

    /// Like [`tell`](Self::tell), with the user as they are in the database now.
    pub(super) async fn tell_about(&self, user_id: &str, event: fn(UserRecord) -> Event) {
        if self.events.is_none() {
            return;
        }
        match self.find_user_by_id(user_id).await {
            Ok(Some(user)) => self.tell(event(user)).await,
            Ok(None) => {}
            // What happened is still true.
            Err(err) => tracing::error!(error = %err, "could not tell the app about an event"),
        }
    }
}
