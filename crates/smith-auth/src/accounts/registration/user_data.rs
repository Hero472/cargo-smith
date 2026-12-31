//! What the app itself wants to know about its users.

use async_trait::async_trait;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::stores::UserRecord;
use crate::{Accounts, AuthError, CurrentUser};

/// Asks users for your own data when they register, such as their company, and keeps it in
/// your own table. Turn it on with [`with_user_data`](crate::AccountsBuilder::with_user_data).
///
/// ```
/// use serde::{Deserialize, Serialize};
/// use smith_auth::{AuthError, UserData, UserRecord};
///
/// #[derive(Serialize, Deserialize)]
/// struct Profile {
///     company: String,
///     phone: Option<String>,
/// }
///
/// struct Profiles; // with your database
///
/// #[async_trait::async_trait]
/// impl UserData for Profiles {
///     type Form = Profile;
///     type Profile = Profile;
///
///     async fn check(&self, form: &Profile) -> Result<(), AuthError> {
///         if form.company.trim().is_empty() {
///             return Err(AuthError::InvalidProfile("which company?".into()));
///         }
///         Ok(())
///     }
///
///     async fn save(&self, user: &UserRecord, form: Profile) -> Result<(), AuthError> {
///         // INSERT INTO profiles (user_id, company, phone) ...
///         Ok(())
///     }
///
///     async fn load(&self, user: &UserRecord) -> Result<Option<Profile>, AuthError> {
///         // SELECT ... WHERE user_id = `user.id`
///         Ok(None)
///     }
///
///     async fn delete(&self, user_id: &str) -> Result<(), AuthError> {
///         // DELETE FROM profiles WHERE user_id = ...
///         Ok(())
///     }
/// }
/// ```
///
/// **If a field of the form is required**, so is the profile. Users without one, for
/// example from Google, can log in but do nothing else until they send it. With `phone`
/// alone, nobody would have to.
///
/// To change it later, write your own route, because only you know what may change.
#[async_trait]
pub trait UserData: Send + Sync + 'static {
    /// What users send. **Only what they may decide themselves**: a field such as `plan` or
    /// `is_admin` would let them choose it.
    type Form: DeserializeOwned + Send + Sync;
    /// What users see of themselves. It can be the same type.
    type Profile: Serialize + Send;

    /// Refuses a form, before there is an account. [`AuthError::InvalidProfile`] tells the
    /// user why.
    async fn check(&self, _form: &Self::Form) -> Result<(), AuthError> {
        Ok(())
    }

    /// Stores the form of a user who has none yet. An error undoes the registration.
    ///
    /// Make the ID of the user unique in your table, in case they send it twice at the same
    /// moment.
    async fn save(&self, user: &UserRecord, form: Self::Form) -> Result<(), AuthError>;

    /// `None` if the user has not sent it yet. If a field is required, this runs with every
    /// request with cookies, and at every login and refresh with tokens.
    async fn load(&self, user: &UserRecord) -> Result<Option<Self::Profile>, AuthError>;

    /// Deletes what [`save`](Self::save) stored, if there is any, just before the user is
    /// deleted. If it fails, the user is not deleted either.
    async fn delete(&self, user_id: &str) -> Result<(), AuthError>;
}

/// [`UserData`] for any type of data.
#[async_trait]
pub(in crate::accounts) trait JsonProfiles: Send + Sync {
    /// Whether some field of the form is.
    fn required(&self) -> bool;
    /// Whether all fields are there and of the right type.
    fn read(&self, form: &Value) -> Result<(), AuthError>;
    async fn check(&self, form: &Value) -> Result<(), AuthError>;
    async fn save(&self, user: &UserRecord, form: &Value) -> Result<(), AuthError>;
    async fn load(&self, user: &UserRecord) -> Result<Option<Value>, AuthError>;
    async fn delete(&self, user_id: &str) -> Result<(), AuthError>;
}

fn parse<T: DeserializeOwned>(form: &Value) -> Result<T, AuthError> {
    T::deserialize(form).map_err(|err| AuthError::InvalidProfile(format!("profile: {err}")))
}

#[async_trait]
impl<T: UserData> JsonProfiles for T {
    fn required(&self) -> bool {
        parse::<T::Form>(&json!({})).is_err()
    }

    fn read(&self, form: &Value) -> Result<(), AuthError> {
        parse::<T::Form>(form).map(drop)
    }

    async fn check(&self, form: &Value) -> Result<(), AuthError> {
        UserData::check(self, &parse(form)?).await
    }

    async fn save(&self, user: &UserRecord, form: &Value) -> Result<(), AuthError> {
        UserData::save(self, user, parse(form)?).await
    }

    async fn load(&self, user: &UserRecord) -> Result<Option<Value>, AuthError> {
        let Some(profile) = UserData::load(self, user).await? else {
            return Ok(None);
        };
        serde_json::to_value(profile)
            .map(Some)
            .map_err(|err| AuthError::Internal(format!("profile: {err}")))
    }

    async fn delete(&self, user_id: &str) -> Result<(), AuthError> {
        UserData::delete(self, user_id).await
    }
}

impl Accounts {
    /// Saves the profile of a user who registered without one, for example with Google. The
    /// form is what [`UserData::Form`] is read from.
    ///
    /// With tokens, the user has to refresh them before the app notices.
    ///
    /// # Errors
    /// [`AuthError::InvalidProfile`], whatever your [`UserData`] returns, and
    /// [`AuthError::Invalid`] if they have one already.
    pub async fn create_profile(&self, user: &CurrentUser, form: &Value) -> Result<(), AuthError> {
        let profiles = self.user_data.as_deref();
        let profiles = profiles.ok_or(AuthError::NotFound("there are no profiles"))?;
        let (user, _) = self.open_login(user).await?;
        profiles.read(form)?;
        if profiles.load(&user).await?.is_some() {
            return Err(AuthError::Invalid("you have a profile already"));
        }
        profiles.check(form).await?;
        profiles.save(&user, form).await
    }

    /// Whether the app accepts a profile that has the right fields.
    pub(in crate::accounts) async fn check_profile(
        &self,
        form: Option<&Value>,
    ) -> Result<(), AuthError> {
        match (&self.user_data, form) {
            (Some(profiles), Some(form)) => profiles.check(form).await,
            _ => Ok(()),
        }
    }

    pub(in crate::accounts) async fn save_profile(
        &self,
        user: &UserRecord,
        form: Option<&Value>,
    ) -> Result<(), AuthError> {
        match (&self.user_data, form) {
            (Some(profiles), Some(form)) => profiles.save(user, form).await,
            _ => Ok(()),
        }
    }

    pub(crate) fn has_profiles(&self) -> bool {
        self.user_data.is_some()
    }

    /// What the user sent, or `None` without it or without
    /// [`with_user_data`](crate::AccountsBuilder::with_user_data).
    pub(crate) async fn load_profile(&self, user: &UserRecord) -> Result<Option<Value>, AuthError> {
        match &self.user_data {
            Some(profiles) => profiles.load(user).await,
            None => Ok(None),
        }
    }

    /// Whether the user has to send a profile before anything else.
    pub(in crate::accounts) async fn profile_needed(
        &self,
        user: &UserRecord,
    ) -> Result<bool, AuthError> {
        match &self.user_data {
            Some(profiles) if profiles.required() => Ok(profiles.load(user).await?.is_none()),
            _ => Ok(false),
        }
    }
}
