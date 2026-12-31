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
    /// Logins of a user ended: they logged out, changed their password, were blocked or
    /// deleted, or a refresh token was used twice. Close what they still have open, such as
    /// a WebSocket.
    ///
    /// It can come more than once, and also if no login was open. It does **not** come when a
    /// login expires. An access token already issued works until it expires.
    LoggedOut {
        user_id: String,
        /// The [`session_id`](crate::CurrentUser::session_id) of the login that ended, or
        /// `None` if all of them did.
        session_id: Option<String>,
    },
    /// Someone chose a new password, also after forgetting the old one.
    PasswordChanged(UserRecord),
    /// Someone was blocked. The user has the reason, and until when.
    Blocked(UserRecord),
    /// An account was deleted. With its ID, because the rest is gone.
    Deleted(String),
}

/// Does something of your own whenever something happens to an account, such as keeping a
/// history. Turn it on with [`with_events`](crate::AccountsBuilder::with_events).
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
///
/// Do not log the user out when you are told [`Event::LoggedOut`]: that would tell you again,
/// without end.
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

    /// Tells that one login of a user ended, or all of them.
    pub(super) async fn tell_logged_out(&self, user_id: &str, session_id: Option<&str>) {
        self.tell(Event::LoggedOut {
            user_id: user_id.to_string(),
            session_id: session_id.map(str::to_string),
        })
        .await;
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

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::*;
    use crate::accounts::test_utils::{PASSWORD, builder, registration, session};
    use crate::common::lock;
    use crate::{AuthService, Role, generate_secret};

    /// Of which user, and which login.
    type End = (String, Option<String>);

    /// The logins that ended.
    #[derive(Clone, Default)]
    struct Ended(Arc<Mutex<Vec<End>>>);

    #[async_trait]
    impl Events for Ended {
        async fn on_event(&self, event: Event) {
            if let Event::LoggedOut {
                user_id,
                session_id,
            } = event
            {
                lock(&self.0).push((user_id, session_id));
            }
        }
    }

    impl Ended {
        fn take(&self) -> Vec<End> {
            std::mem::take(&mut *lock(&self.0))
        }
    }

    #[actix_web::test]
    async fn tells_when_logins_end() {
        let ended = Ended::default();
        let accounts = builder().with_events(ended.clone()).build().unwrap();
        let system = accounts.as_system();
        let ana = registration("ana", PASSWORD);
        let user = system.create_user(ana, Role::USER).await.unwrap();
        let ttl = Duration::from_secs(60);

        // One login
        let cookie = accounts
            .start_session(&user.logged_in(), ttl)
            .await
            .unwrap();
        let current = accounts.session_user(&cookie).await.unwrap().unwrap();
        assert!(ended.take().is_empty());
        accounts.logout(&current).await.unwrap();
        let one = |id: &Option<String>| vec![(user.id.clone(), id.clone())];
        assert!(current.session_id.is_some());
        assert_eq!(ended.take(), one(&current.session_id));

        // A refresh token that was stolen
        let auth = AuthService::new(generate_secret()).unwrap();
        let first = accounts
            .issue_tokens(&auth, &user.logged_in())
            .await
            .unwrap();
        let second = accounts.refresh_tokens(&auth, &first.refresh_token).await;
        let second = second.unwrap().refresh_token;
        accounts.refresh_tokens(&auth, &second).await.unwrap();
        assert!(ended.take().is_empty());
        let again = accounts.refresh_tokens(&auth, &first.refresh_token).await;
        assert!(again.is_err());
        let id = auth.verify_refresh_token(&second).unwrap().sid;
        assert_eq!(ended.take(), one(&id));

        // All logins, maybe more than once
        let all = (user.id.clone(), None);
        let all_ended = || {
            let ended = ended.take();
            !ended.is_empty() && ended.iter().all(|end| *end == all)
        };
        accounts.logout_everywhere(&user.id).await.unwrap();
        assert!(all_ended());
        let ana = session(&accounts, &user).await;
        let change = accounts.change_password(&ana, PASSWORD, "battery staple");
        change.await.unwrap();
        assert!(all_ended());
        system.block(&user.id, None, None).await.unwrap();
        assert!(all_ended());
        system.delete_user(&user.id).await.unwrap();
        assert!(all_ended());
    }
}
