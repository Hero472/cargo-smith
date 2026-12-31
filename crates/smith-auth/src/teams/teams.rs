//! Creating and finding teams.

use std::time::SystemTime;

use super::Member;
use super::team_roles::{TeamRoles, is_leader};
use crate::roles::is_admin;
use crate::stores::{NewTeam, Team, TeamMember, TeamStore};
use crate::{Accounts, AuthError, CurrentUser, Permission, Role};

const MAX_NAME_CHARS: usize = 100;
/// The same whether the team does not exist or the user is not in it.
pub(super) const NOT_FOUND: AuthError = AuthError::NotFound("team not found");

pub(crate) struct TeamSettings {
    pub(super) store: Box<dyn TeamStore>,
    pub(super) roles: TeamRoles,
}

impl TeamSettings {
    /// # Panics
    /// Like [`AccountsBuilder::with_teams`](crate::AccountsBuilder::with_teams).
    pub(crate) fn new(store: impl TeamStore, roles: &[Role]) -> Result<Self, AuthError> {
        Ok(Self {
            store: Box::new(store),
            roles: TeamRoles::new(roles)?,
        })
    }

    /// Takes a user out of all their teams, also as the only leader.
    pub(crate) async fn forget_user(&self, user_id: &str) -> Result<(), AuthError> {
        self.store.remove_user(user_id).await?;
        Ok(())
    }

    pub(super) fn member(&self, member: TeamMember) -> Member {
        let role = self.roles.find(&member.role);
        Member {
            team_id: member.team_id,
            user_id: member.user_id,
            role: member.role,
            permissions: role.map_or_else(Vec::new, |role| role.permission_names()),
        }
    }

    /// Adds a member with a role that the team uses. Returns `false` if they are in it
    /// already.
    pub(crate) async fn add(
        &self,
        accounts: &Accounts,
        team_id: &str,
        user_id: &str,
        role: Role,
    ) -> Result<bool, AuthError> {
        self.check_role(team_id, role).await?;
        if accounts.find_user_by_id(user_id).await?.is_none() {
            return Err(AuthError::NotFound("user not found"));
        }
        let member = TeamMember {
            team_id: team_id.to_string(),
            user_id: user_id.to_string(),
            role: role.as_str().to_string(),
            joined_at: SystemTime::now(),
        };
        let added = self.store.add_member(member).await?;
        // The team may have been deleted at the same moment.
        if added && self.store.find(team_id).await?.is_none() {
            let role = role.as_str();
            self.store.remove_member(team_id, user_id, role).await?;
            return Err(NOT_FOUND);
        }
        Ok(added)
    }

    /// Whether the team exists and uses a role.
    pub(super) async fn check_role(&self, team_id: &str, role: Role) -> Result<(), AuthError> {
        let team = self.store.find(team_id).await?.ok_or(NOT_FOUND)?;
        if role != Role::LEADER && !team.roles.iter().any(|name| name == role.as_str()) {
            return Err(AuthError::Invalid("this team does not have that role"));
        }
        Ok(())
    }

    /// The names to store for a team. The leader is always there and not one of them.
    pub(super) fn role_names(&self, roles: &[Role]) -> Result<Vec<String>, AuthError> {
        let mut names: Vec<String> = Vec::new();
        for role in roles.iter().filter(|role| **role != Role::LEADER) {
            let name = role.as_str();
            if self.roles.find(name).is_none() {
                return Err(AuthError::Invalid("unknown role"));
            }
            if !names.iter().any(|other| other == name) {
                names.push(name.to_string());
            }
        }
        Ok(names)
    }

    /// Removes a member. Fails for the last leader.
    pub(super) async fn remove(&self, member: &TeamMember) -> Result<bool, AuthError> {
        let (team, user, role) = (&member.team_id, &member.user_id, &member.role);
        self.check_other_leader(member).await?;
        let removed = self.store.remove_member(team, user, role).await?;
        // Two leaders may leave at the same moment.
        if removed
            && is_leader(role)
            && self.leaders(team).await? == 0
            && self.store.find(team).await?.is_some()
        {
            self.store.add_member(member.clone()).await?;
            return Err(last_leader());
        }
        Ok(removed)
    }

    /// Changes the role of a member. Fails for the last leader.
    pub(super) async fn change(&self, member: &TeamMember, to: Role) -> Result<bool, AuthError> {
        let (team, user, from) = (&member.team_id, &member.user_id, &member.role);
        let to = to.as_str();
        if from == to {
            return Ok(true);
        }
        self.check_other_leader(member).await?;
        let changed = self.store.change_role(team, user, from, to).await?;
        if changed && is_leader(from) && self.leaders(team).await? == 0 {
            self.store.change_role(team, user, to, from).await?;
            return Err(last_leader());
        }
        Ok(changed)
    }

    async fn check_other_leader(&self, member: &TeamMember) -> Result<(), AuthError> {
        if is_leader(&member.role) && self.leaders(&member.team_id).await? <= 1 {
            return Err(last_leader());
        }
        Ok(())
    }

    async fn leaders(&self, team_id: &str) -> Result<usize, AuthError> {
        let members = self.store.members(team_id).await?;
        Ok(members.iter().filter(|m| is_leader(&m.role)).count())
    }
}

fn last_leader() -> AuthError {
    AuthError::Forbidden("a team needs a leader, name another one first".into())
}

pub(super) fn check_name(name: &str) -> Result<String, AuthError> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(AuthError::Invalid(
            "the name of a team must have 1 to 100 characters",
        ));
    }
    Ok(name.to_string())
}

/// The teams of an app. From [`Accounts::teams`].
///
/// Each member has one role in each team, and someone can be the leader of one and an
/// editor in another:
///
/// ```
/// use smith_auth::{Accounts, AuthError, CurrentUser, Permission};
///
/// const EDIT_POSTS: Permission = Permission::new("edit_posts");
///
/// async fn edit_post(accounts: &Accounts, user: CurrentUser, team_id: &str) -> Result<(), AuthError> {
///     let member = accounts.teams().member(team_id, &user).await?; // or answer 404
///     member.require(EDIT_POSTS)?; // or answer 403
///     // ... only touch the posts of `member.team_id`
///     Ok(())
/// }
/// ```
///
/// To add, promote or remove members, use [`ActingAs::in_team`](crate::ActingAs::in_team).
///
/// # Errors
/// All functions return [`AuthError::TeamsNotConfigured`] without
/// [`with_teams`](crate::AccountsBuilder::with_teams).
#[derive(Clone, Copy)]
pub struct Teams<'a>(&'a Accounts);

impl Accounts {
    /// The teams, after [`with_teams`](crate::AccountsBuilder::with_teams).
    pub fn teams(&self) -> Teams<'_> {
        Teams(self)
    }

    pub(crate) fn team_settings(&self) -> Result<&TeamSettings, AuthError> {
        self.teams.as_deref().ok_or(AuthError::TeamsNotConfigured)
    }
}

impl Teams<'_> {
    /// Creates a team that uses some of the roles given to [`with_teams`](crate::AccountsBuilder::with_teams).
    /// The user `leader_id` becomes its [`Role::LEADER`].
    ///
    /// It does not check who asks for it.
    pub async fn create(
        self,
        name: &str,
        roles: &[Role],
        leader_id: &str,
    ) -> Result<Team, AuthError> {
        let teams = self.0.team_settings()?;
        let (name, roles) = (check_name(name)?, teams.role_names(roles)?);
        if self.0.find_user_by_id(leader_id).await?.is_none() {
            return Err(AuthError::NotFound("user not found"));
        }
        let team = teams.store.create(NewTeam { name, roles }).await?;
        teams.add(self.0, &team.id, leader_id, Role::LEADER).await?;
        Ok(team)
    }

    /// What a user is in a team. It asks the database, so whoever was removed is out at
    /// once. Whether the user was blocked is not checked, as for any other request.
    ///
    /// # Errors
    /// [`AuthError::NotFound`] if they are not in the team, whether it exists or not.
    /// That includes administrators of the app, unless
    /// [`admins_enter_teams`](crate::AccountsConfig::admins_enter_teams) is set.
    pub async fn member(self, team_id: &str, user: &CurrentUser) -> Result<Member, AuthError> {
        let teams = self.0.team_settings()?;
        if let Some(member) = teams.store.find_member(team_id, &user.id).await? {
            return Ok(teams.member(member));
        }
        if self.0.admins_enter_teams()
            && is_admin(&self.0.current_role(user).await?)
            && teams.store.find(team_id).await?.is_some()
        {
            return Ok(Member {
                team_id: team_id.to_string(),
                user_id: user.id.clone(),
                role: Role::LEADER.as_str().to_string(),
                permissions: Vec::new(),
            });
        }
        Err(NOT_FOUND)
    }

    /// The teams a user is in, and what they are there.
    pub async fn of(self, user_id: &str) -> Result<Vec<(Team, Member)>, AuthError> {
        let teams = self.0.team_settings()?;
        let mut found = Vec::new();
        for member in teams.store.memberships(user_id).await? {
            if let Some(team) = teams.store.find(&member.team_id).await? {
                found.push((team, teams.member(member)));
            }
        }
        Ok(found)
    }

    /// Finds a team by its ID. It does not check who asks for it.
    pub async fn find(self, team_id: &str) -> Result<Option<Team>, AuthError> {
        Ok(self.0.team_settings()?.store.find(team_id).await?)
    }

    /// Finds a role for teams by its name, for example from a request.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] if there is no such role.
    pub fn find_role(self, name: &str) -> Result<Role, AuthError> {
        let role = self.0.team_settings()?.roles.find(name);
        role.ok_or(AuthError::Invalid("unknown role"))
    }

    /// Takes a user out of a team, because they want to. Returns `false` if they are not
    /// in it.
    ///
    /// # Errors
    /// [`AuthError::Forbidden`] for the last leader, who has to name another one first,
    /// or delete the team.
    pub async fn leave(self, team_id: &str, user: &CurrentUser) -> Result<bool, AuthError> {
        let teams = self.0.team_settings()?;
        match teams.store.find_member(team_id, &user.id).await? {
            Some(member) => teams.remove(&member).await,
            None => Ok(false),
        }
    }

    /// All teams of the app, up to `limit` at a time. For the next ones, pass the ID of
    /// the last one as `after`.
    ///
    /// Needs [`Permission::MANAGE_TEAMS`].
    pub async fn all(
        self,
        user: &CurrentUser,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Team>, AuthError> {
        let teams = self.0.team_settings()?;
        self.0.require_now(user, Permission::MANAGE_TEAMS).await?;
        Ok(teams.store.list(after, limit).await?)
    }
}
