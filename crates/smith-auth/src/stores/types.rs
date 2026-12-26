use std::time::SystemTime;

use serde::Serialize;
use thiserror::Error;

/// Why a store operation failed.
#[derive(Debug, Error)]
pub enum StoreError {
    #[error("username already exists")]
    DuplicateUsername,
    #[error("email already exists")]
    DuplicateEmail,
    #[error("{0}")]
    Other(String),
}

/// A registered user. Deliberately not serializable: it holds the password hash.
#[derive(Clone)]
pub struct UserRecord {
    pub id: String,
    /// `None` for users who only have an email.
    pub username: Option<String>,
    pub email: Option<String>,
    /// When the user proved that the email is theirs. Until then, don't trust it.
    pub email_verified_at: Option<SystemTime>,
    /// `None` for users who only log in some other way.
    pub password_hash: Option<String>,
    pub role: String,
    /// Set while a user is blocked. See [`is_blocked`](Self::is_blocked).
    pub blocked_at: Option<SystemTime>,
    /// When the block ends by itself. `None` means it does not.
    pub blocked_until: Option<SystemTime>,
    /// For administrators. Not shown to the user.
    pub blocked_reason: Option<String>,
    pub created_at: SystemTime,
    pub updated_at: SystemTime,
}

impl UserRecord {
    /// Whether the user is blocked right now. Blocked users cannot log in.
    pub fn is_blocked(&self) -> bool {
        self.blocked_at.is_some()
            && self
                .blocked_until
                .is_none_or(|until| until > SystemTime::now())
    }

    /// Whether the user has an email that they have not verified. Until then it may
    /// belong to someone else.
    pub fn email_unverified(&self) -> bool {
        self.email.is_some() && self.email_verified_at.is_none()
    }

    /// Whether the user was [invited](crate::ActingAs::invite) and has not chosen a password
    /// yet.
    pub fn is_invited(&self) -> bool {
        self.password_hash.is_none() && self.email_unverified()
    }
}

/// A user to be stored. The store adds the ID and the dates.
#[derive(Clone)]
pub struct NewUser {
    pub username: Option<String>,
    pub email: Option<String>,
    pub email_verified_at: Option<SystemTime>,
    pub password_hash: Option<String>,
    pub role: String,
}

/// One change to a stored user.
///
/// Each one only touches its own fields, so that simultaneous changes, such as a
/// block and a new password, cannot undo each other.
#[derive(Clone)]
pub enum UserChange {
    /// Sets `password_hash`.
    Password(String),
    /// Sets `role`.
    Role(String),
    /// Sets `username`, or removes it.
    Username(Option<String>),
    /// Sets `email` and `email_verified_at`.
    Email {
        address: String,
        verified_at: Option<SystemTime>,
    },
    /// Sets `email_verified_at`, but only if `email` is still `address`.
    VerifyEmail { address: String, at: SystemTime },
    /// Sets `blocked_at`, `blocked_until` and `blocked_reason`.
    Block {
        at: SystemTime,
        until: Option<SystemTime>,
        reason: Option<String>,
    },
    /// Clears `blocked_at`, `blocked_until` and `blocked_reason`.
    Unblock,
}

/// What a verification allows. One is never accepted for another purpose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Purpose {
    /// Proves that the user receives messages at their email.
    VerifyEmail,
    /// Sets a new password without knowing the old one.
    ResetPassword,
    /// Sets the first password of someone who was invited.
    Invitation,
}

impl Purpose {
    /// A stable name to store in a database.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::VerifyEmail => "verify_email",
            Self::ResetPassword => "reset_password",
            Self::Invitation => "invitation",
        }
    }

    /// The opposite of [`as_str`](Self::as_str).
    pub fn parse(name: &str) -> Option<Self> {
        [Self::VerifyEmail, Self::ResetPassword, Self::Invitation]
            .into_iter()
            .find(|purpose| purpose.as_str() == name)
    }
}

/// A link sent to a user, waiting to be used.
///
/// There can be several for the same user. It contains hashes only.
#[derive(Clone)]
pub struct Verification {
    pub user_id: String,
    pub purpose: Purpose,
    /// The address the message was sent to.
    pub email: String,
    /// Unique.
    pub token_hash: String,
    /// Of the code sent with the link, if there was one.
    pub code_hash: Option<String>,
    /// How many times a code was tried.
    pub code_attempts: u32,
    pub sent_at: SystemTime,
    /// When this can be deleted. The link works until then, a code for less.
    pub expires_at: SystemTime,
}

/// One login of one user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// For cookie sessions, a hash of the cookie rather than the cookie itself.
    pub id: String,
    pub user_id: String,
    /// The only refresh token still accepted. `None` for cookie sessions.
    pub refresh_id: Option<String>,
    /// The refresh token before `refresh_id`, accepted for a few more seconds in
    /// case the client never received the new one.
    pub previous_refresh_id: Option<String>,
    /// When `refresh_id` last replaced `previous_refresh_id`.
    pub rotated_at: Option<SystemTime>,
    /// When the user logged in. Refreshing does not change it.
    pub created_at: SystemTime,
    pub expires_at: SystemTime,
}

/// A group of users, in which each has a role.
///
/// Serializes as `{"id", "name", "roles"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Team {
    pub id: String,
    /// For display. Several teams can have the same.
    pub name: String,
    /// The names of the roles that its members can have, besides the leader.
    pub roles: Vec<String>,
    #[serde(skip)]
    pub created_at: SystemTime,
    #[serde(skip)]
    pub updated_at: SystemTime,
}

/// A team to be stored. The store adds the ID and the dates.
#[derive(Debug, Clone)]
pub struct NewTeam {
    pub name: String,
    pub roles: Vec<String>,
}

/// One change to a stored team.
#[derive(Debug, Clone)]
pub enum TeamChange {
    /// Sets `name`.
    Name(String),
    /// Replaces `roles`.
    Roles(Vec<String>),
}

/// One user in one team.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamMember {
    pub team_id: String,
    pub user_id: String,
    pub role: String,
    pub joined_at: SystemTime,
}

/// The account that a user has at another provider, such as Google.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// The name of the [`ProviderKind`](crate::ProviderKind).
    pub provider: String,
    /// The ID of the user at the provider. Unlike an email, it never changes.
    pub subject: String,
    pub user_id: String,
    pub connected_at: SystemTime,
}

/// A login with a provider that was started and not finished yet. It contains hashes
/// only.
#[derive(Clone)]
pub struct LoginAttempt {
    /// Unique. Of the value that comes back with the user.
    pub state_hash: String,
    /// Of the cookie that only the browser of the user has.
    pub browser_hash: String,
    pub provider: String,
    /// The [`Session`] of a user who is connecting a provider. `None` to log in.
    pub session_id: Option<String>,
    /// When this can be deleted.
    pub expires_at: SystemTime,
}

/// The second step of the logins of one user. Not printable with `{:?}`.
#[derive(Clone)]
pub struct TwoFactor {
    /// Unique.
    pub user_id: String,
    /// What the codes are made from, encrypted.
    pub secret: String,
    /// When the user asked for it.
    pub started_at: SystemTime,
    /// When the user typed the first code. Until then, logins do not need one.
    pub enabled_at: Option<SystemTime>,
    /// The time of the last code that was used, in steps of 30 seconds. Older ones are
    /// rejected.
    pub last_step: Option<u64>,
    /// Of the recovery codes that were not used yet.
    pub recovery_hashes: Vec<String>,
}

/// A login that still waits for a code. The user has shown their password, or logged in with
/// a provider.
#[derive(Clone)]
pub struct PendingLogin {
    /// Unique. Of the token in [`Login::CodeNeeded`](crate::Login::CodeNeeded).
    pub token_hash: String,
    pub user_id: String,
    /// When this can be deleted.
    pub expires_at: SystemTime,
}
