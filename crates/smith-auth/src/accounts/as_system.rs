//! Actions on users that the app does by itself.

use std::time::SystemTime;

use super::accounts::Inner;
use super::events::Event;
use super::{Accounts, validation};
use crate::stores::{StoreError, UserChange, UserRecord};
use crate::{AuthError, Registration, Role};

/// Does something to a user without asking who wants it. From
/// [`Accounts::as_system`].
///
/// For startup code, scheduled jobs, or users who delete their own account. When
/// someone asks for an action on *another* user, use [`Accounts::acting_as`].
#[derive(Clone, Copy)]
pub struct AsSystem<'a>(pub(crate) &'a Accounts);

impl Accounts {
    /// For actions that the app does by itself, **without any check** of who asks:
    ///
    /// ```
    /// # use smith_auth::{Accounts, AuthError, CurrentUser};
    /// async fn delete_my_account(accounts: &Accounts, user: CurrentUser) -> Result<bool, AuthError> {
    ///     accounts.as_system().delete_user(&user.id).await
    /// }
    /// ```
    pub fn as_system(&self) -> AsSystem<'_> {
        AsSystem(self)
    }
}

impl AsSystem<'_> {
    /// Creates a user with a chosen role. Either the username or the email can be left
    /// out, and no message is sent. The profile can be left out too, and the user is asked
    /// for it later if it is required.
    pub async fn create_user(
        self,
        registration: Registration,
        role: Role,
    ) -> Result<UserRecord, AuthError> {
        let accounts = self.0;
        accounts.find_role(role.as_str())?;
        let mut registration = accounts.validate(registration)?;
        let profile = registration.profile.take();
        accounts.check_profile(profile.as_ref()).await?;
        let user = accounts.store(registration, role).await?;
        accounts
            .save_profile_or_undo(&user, profile.as_ref())
            .await?;
        accounts.tell(Event::Registered(user.clone())).await;
        Ok(user)
    }

    /// Blocks a user and ends all their logins. Returns `false` if there is no such user.
    ///
    /// The block ends at `until`, or stays until [`unblock`](Self::unblock) if that
    /// is `None`. The reason is stored for administrators and not shown to the user.
    ///
    /// # Errors
    /// [`AuthError::Forbidden`] if this is the last super admin.
    pub async fn block(
        self,
        user_id: &str,
        until: Option<SystemTime>,
        reason: Option<&str>,
    ) -> Result<bool, AuthError> {
        let accounts = self.0;
        let Some(user) = accounts.inner.users.find_by_id(user_id).await? else {
            return Ok(false);
        };
        let change = UserChange::Block {
            at: SystemTime::now(),
            until,
            reason: reason.map(str::to_string),
        };
        let undo = UserChange::Unblock;
        let found = accounts
            .change_unless_last_admin(&user, change, undo)
            .await?;
        accounts.logout_everywhere(user_id).await?;
        if found {
            accounts.tell_about(user_id, Event::Blocked).await;
        }
        Ok(found)
    }

    /// Lets a blocked user log in again. Returns `false` if there is no such user.
    pub async fn unblock(self, user_id: &str) -> Result<bool, AuthError> {
        let accounts = self.0;
        let change = UserChange::Unblock;
        Ok(accounts.inner.users.update(user_id, change).await?)
    }

    /// Deletes a user and ends all their logins. Returns `false` if there is no such user.
    ///
    /// They also leave their teams. If they were the only leader of one, an administrator
    /// has to name another. Your own data about the user is only deleted by your
    /// [`UserData`](crate::UserData) and your [`Events`](crate::Events).
    ///
    /// If it fails halfway, for example because the database is down, the user stays blocked.
    /// Call it again to do the rest. Users who delete their own account cannot do that
    /// themselves, as they are logged out.
    ///
    /// # Errors
    /// [`AuthError::Forbidden`] if this is the last super admin.
    pub async fn delete_user(self, user_id: &str) -> Result<bool, AuthError> {
        let accounts = self.0;
        // Takes the power from a super admin first, because deleting cannot be undone.
        let user = accounts.inner.users.find_by_id(user_id).await?;
        if user.is_some_and(|user| user.role == Role::SUPER_ADMIN.as_str()) {
            self.change_role(user_id, Role::USER).await?;
        }
        let found = accounts.remove_user(user_id).await?;
        if found {
            accounts.tell(Event::Deleted(user_id.to_string())).await;
        }
        Ok(found)
    }

    /// Adds a user to a team, for example after they accepted an invitation. Returns
    /// `false` if they are in it already.
    pub async fn add_to_team(
        self,
        team_id: &str,
        user_id: &str,
        role: Role,
    ) -> Result<bool, AuthError> {
        let teams = self.0.team_settings()?;
        teams.add(self.0, team_id, user_id, role).await
    }

    /// Changes the role of a user. Returns `false` if there is no such user.
    ///
    /// With cookie sessions it applies at once. With JWTs, handlers see the old role
    /// until the access token expires, 15 minutes by default.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] if the role is not registered, and
    /// [`AuthError::Forbidden`] if this is the last super admin.
    pub async fn change_role(self, user_id: &str, role: Role) -> Result<bool, AuthError> {
        let accounts = self.0;
        accounts.find_role(role.as_str())?;
        let Some(user) = accounts.inner.users.find_by_id(user_id).await? else {
            return Ok(false);
        };
        if user.role == role.as_str() {
            return Ok(true);
        }
        let undo = UserChange::Role(user.role.clone());
        let change = UserChange::Role(role.as_str().to_string());
        accounts.change_unless_last_admin(&user, change, undo).await
    }

    /// Changes a username, or removes it with `None`. Returns `false` if there is no such
    /// user. Reserved names are allowed.
    ///
    /// # Errors
    /// Like [`Accounts::change_username`], which is for users who rename themselves.
    pub async fn change_username(
        self,
        user_id: &str,
        username: Option<&str>,
    ) -> Result<bool, AuthError> {
        let Inner { users, config, .. } = &*self.0.inner;
        let username = username.map(validation::normalize);
        if let Some(username) = &username {
            validation::check_username(username, config)?;
        } else {
            if config.username_required {
                return Err(AuthError::Invalid("username is required"));
            }
            match users.find_by_id(user_id).await? {
                Some(user) if user.email.is_none() => {
                    return Err(AuthError::Invalid("username or email is required"));
                }
                Some(_) => {}
                None => return Ok(false),
            }
        }
        let changed = users.update(user_id, UserChange::Username(username)).await;
        changed.map_err(|e| match e {
            StoreError::DuplicateUsername => AuthError::UsernameTaken,
            other => other.into(),
        })
    }
}
