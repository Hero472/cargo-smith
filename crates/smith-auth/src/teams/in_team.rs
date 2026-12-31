//! Changing a team and its members, by someone who may not be allowed to.

use super::Member;
use super::service::{NOT_FOUND, TeamSettings, check_name};
use super::team_roles::Authority;
use crate::stores::{TeamChange, TeamMember};
use crate::{Accounts, AuthError, CurrentUser, Permission, Role};

/// Changes a team if this user may. From [`ActingAs::in_team`](crate::ActingAs::in_team).
///
/// Members need [`Permission::MANAGE_MEMBERS`] or [`Permission::EDIT_TEAM`] in the team,
/// and power over the other member:
///
/// * [`Role::LEADER`] has all permissions, and power over everyone but other leaders.
/// * Your own roles have power over the ones they [manage](Role::manages).
///
/// Users with [`Permission::MANAGE_TEAMS`] in the app, such as administrators, can do all
/// of this in any team, without being in it. They do not see its data.
///
/// The role of the user is read from the database every time.
///
/// # Errors
/// All actions return [`AuthError::Forbidden`] if they are not allowed, and
/// [`AuthError::NotFound`] to users who are not in the team.
#[derive(Clone, Copy)]
pub struct InTeam<'a> {
    pub(crate) accounts: &'a Accounts,
    pub(crate) user: &'a CurrentUser,
    pub(crate) team_id: &'a str,
}

impl InTeam<'_> {
    /// Everyone in the team. Any member can see it.
    pub async fn members(self) -> Result<Vec<Member>, AuthError> {
        let (teams, _) = self.authority().await?;
        let members = teams.store.members(self.team_id).await?;
        Ok(members.into_iter().map(|m| teams.member(m)).collect())
    }

    /// Adds a user. Returns `false` if they are in the team already. Needs
    /// [`Permission::MANAGE_MEMBERS`].
    ///
    /// The user is not asked. To invite someone, wait for their answer and then use
    /// [`AsSystem::add_to_team`](crate::AsSystem::add_to_team).
    ///
    /// The role cannot have permissions that the acting user lacks.
    pub async fn add(self, user_id: &str, role: Role) -> Result<bool, AuthError> {
        let (teams, authority) = self.authority_with(Permission::MANAGE_MEMBERS).await?;
        let role = may_give(teams, &authority, role)?;
        teams.add(self.accounts, self.team_id, user_id, role).await
    }

    /// Changes the role of a member. Returns `false` if they are not in the team. Needs
    /// [`Permission::MANAGE_MEMBERS`].
    ///
    /// A leader can name other leaders, and step down if there is another one.
    pub async fn change_role(self, user_id: &str, new: Role) -> Result<bool, AuthError> {
        let (teams, authority) = self.authority_with(Permission::MANAGE_MEMBERS).await?;
        let new = may_give(teams, &authority, new)?;
        let Some(member) = teams.store.find_member(self.team_id, user_id).await? else {
            return Ok(false);
        };
        let steps_down = member.user_id == self.user.id && member.role == Role::LEADER.as_str();
        if !steps_down {
            has_power_over(teams, &authority, &member)?;
        }
        teams.check_role(self.team_id, new).await?;
        teams.change(&member, new).await
    }

    /// Removes a member. Returns `false` if they are not in the team. Needs
    /// [`Permission::MANAGE_MEMBERS`]. To go oneself, there is
    /// [`Teams::leave`](crate::Teams::leave).
    pub async fn remove(self, user_id: &str) -> Result<bool, AuthError> {
        let (teams, authority) = self.authority_with(Permission::MANAGE_MEMBERS).await?;
        let Some(member) = teams.store.find_member(self.team_id, user_id).await? else {
            return Ok(false);
        };
        has_power_over(teams, &authority, &member)?;
        teams.remove(&member).await
    }

    /// Changes the name. Needs [`Permission::EDIT_TEAM`].
    pub async fn rename(self, name: &str) -> Result<bool, AuthError> {
        let (teams, _) = self.authority_with(Permission::EDIT_TEAM).await?;
        let change = TeamChange::Name(check_name(name)?);
        Ok(teams.store.update(self.team_id, change).await?)
    }

    /// Replaces the roles that the team uses. Needs [`Permission::EDIT_TEAM`].
    ///
    /// # Errors
    /// [`AuthError::Invalid`] if a member still has a role that is taken away.
    pub async fn set_roles(self, roles: &[Role]) -> Result<bool, AuthError> {
        let (teams, _) = self.authority_with(Permission::EDIT_TEAM).await?;
        let roles = teams.role_names(roles)?;
        let members = teams.store.members(self.team_id).await?;
        let in_use = |m: &TeamMember| m.role != Role::LEADER.as_str() && !roles.contains(&m.role);
        if members.iter().any(in_use) {
            return Err(AuthError::Invalid("a member still has one of these roles"));
        }
        let change = TeamChange::Roles(roles);
        Ok(teams.store.update(self.team_id, change).await?)
    }

    /// Deletes the team. Only for leaders, and users with [`Permission::MANAGE_TEAMS`] in
    /// the app.
    ///
    /// Your own data of the team is not touched.
    pub async fn delete(self) -> Result<bool, AuthError> {
        let (teams, authority) = self.authority().await?;
        match authority {
            Authority::Member(role) if role != Role::LEADER.as_str() => Err(AuthError::Forbidden(
                "only a leader can delete the team".into(),
            )),
            _ => Ok(teams.store.delete(self.team_id).await?),
        }
    }

    /// What lets the user change this team.
    async fn authority(&self) -> Result<(&TeamSettings, Authority), AuthError> {
        let teams = self.accounts.team_settings()?;
        let role = self.accounts.current_role(self.user).await?;
        let everywhere = self.accounts.roles.can(&role, Permission::MANAGE_TEAMS);
        if everywhere && teams.store.find(self.team_id).await?.is_some() {
            return Ok((teams, Authority::Outside));
        }
        let member = teams.store.find_member(self.team_id, &self.user.id).await?;
        let member = member.ok_or(NOT_FOUND)?;
        Ok((teams, Authority::Member(member.role)))
    }

    async fn authority_with(
        &self,
        permission: Permission,
    ) -> Result<(&TeamSettings, Authority), AuthError> {
        let (teams, authority) = self.authority().await?;
        if !teams.roles.can(&authority, permission) {
            return Err(AuthError::missing(permission));
        }
        Ok((teams, authority))
    }
}

/// Returns the registered role, in case someone made up another with the same name.
fn may_give(teams: &TeamSettings, authority: &Authority, new: Role) -> Result<Role, AuthError> {
    let new = teams.roles.find(new.as_str());
    let new = new.ok_or(AuthError::Invalid("unknown role"))?;
    if teams.roles.may_give(authority, new) {
        Ok(new)
    } else {
        Err(AuthError::Forbidden("you cannot give this role".into()))
    }
}

fn has_power_over(
    teams: &TeamSettings,
    authority: &Authority,
    member: &TeamMember,
) -> Result<(), AuthError> {
    if teams.roles.has_power_over(authority, &member.role) {
        Ok(())
    } else {
        Err(AuthError::Forbidden(
            "you have no power over this member".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::test_utils::{builder, user_with_role};
    use crate::{AccountsConfig, MemoryTeams, Team};

    const EDIT: Permission = Permission::new("edit");
    const DRAW: Permission = Permission::new("draw");
    const EDITOR: Role = Role::new("editor").can(&[EDIT]);
    const DEVELOPER: Role = Role::new("developer");
    const DESIGNER: Role = Role::new("designer").can(&[DRAW]);
    const DEPUTY: Role = Role::new("deputy")
        .can(&[EDIT, Permission::MANAGE_MEMBERS])
        .manages(&[EDITOR, DEVELOPER, DESIGNER]);

    fn with_config(config: AccountsConfig) -> Accounts {
        builder()
            .with_config(config)
            .with_teams(
                MemoryTeams::default(),
                &[EDITOR, DEVELOPER, DESIGNER, DEPUTY],
            )
            .build()
            .unwrap()
    }

    async fn user(accounts: &Accounts, name: &str, role: Role) -> CurrentUser {
        accounts.current_user(&user_with_role(accounts, name, role).await)
    }

    /// Ana leads team A and is an editor in B. Bob is the other way around. Only B has
    /// designers.
    async fn two_teams() -> (Accounts, CurrentUser, CurrentUser, Team, Team) {
        let accounts = with_config(AccountsConfig::default());
        let ana = user(&accounts, "ana", Role::USER).await;
        let bob = user(&accounts, "bob", Role::USER).await;
        let roles = [EDITOR, DEVELOPER, DEPUTY];
        let a = accounts.teams().create(" Team A ", &roles, &ana.id).await;
        let roles = [EDITOR, DEVELOPER, DESIGNER, Role::LEADER];
        let b = accounts.teams().create("Team B", &roles, &bob.id).await;
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!((&*a.name, a.roles.len(), b.roles.len()), ("Team A", 3, 3));
        let in_a = accounts.acting_as(&ana).in_team(&a.id);
        assert!(in_a.add(&bob.id, EDITOR).await.unwrap());
        assert!(!in_a.add(&bob.id, EDITOR).await.unwrap());
        let in_b = accounts.acting_as(&bob).in_team(&b.id);
        assert!(in_b.add(&ana.id, EDITOR).await.unwrap());
        (accounts, ana, bob, a, b)
    }

    fn forbidden<T>(result: Result<T, AuthError>) -> bool {
        matches!(result, Err(AuthError::Forbidden(_)))
    }

    fn not_found<T>(result: Result<T, AuthError>) -> bool {
        matches!(result, Err(AuthError::NotFound(_)))
    }

    #[actix_web::test]
    async fn roles_only_count_in_their_team() {
        let (accounts, ana, bob, a, b) = two_teams().await;
        let teams = accounts.teams();
        let in_a = teams.member(&a.id, &ana).await.unwrap();
        let in_b = teams.member(&b.id, &ana).await.unwrap();
        assert!(in_a.is_leader() && in_a.can(DRAW));
        assert!(in_b.has_role(EDITOR) && in_b.can(EDIT) && forbidden(in_b.require(DRAW)));
        assert!(!ana.can(EDIT));

        let eva = user(&accounts, "eva", Role::USER).await;
        // A leader has no power in another team.
        let acting = accounts.acting_as(&ana).in_team(&b.id);
        assert!(forbidden(acting.add(&eva.id, EDITOR).await));
        assert!(forbidden(acting.remove(&bob.id).await));
        assert!(forbidden(acting.change_role(&ana.id, Role::LEADER).await));
        assert!(forbidden(acting.rename("Mine").await));
        assert!(forbidden(acting.set_roles(&[]).await));
        assert!(forbidden(acting.delete().await));
        assert_eq!(acting.members().await.unwrap().len(), 2);

        // Strangers cannot even tell whether it exists.
        for id in [&*a.id, "nothing"] {
            assert!(not_found(teams.member(id, &eva).await));
            let acting = accounts.acting_as(&eva).in_team(id);
            assert!(not_found(acting.members().await));
            assert!(not_found(acting.add(&eva.id, EDITOR).await));
            assert!(not_found(acting.delete().await));
            assert!(!teams.leave(id, &eva).await.unwrap());
        }

        let mine = teams.of(&ana.id).await.unwrap();
        let mine: Vec<_> = mine.iter().map(|(t, m)| (&*t.name, &*m.role)).collect();
        assert_eq!(mine, [("Team A", "leader"), ("Team B", "editor")]);
    }

    #[actix_web::test]
    async fn teams_have_their_own_set_of_roles() {
        let (accounts, ana, bob, a, b) = two_teams().await;
        let eva = user(&accounts, "eva", Role::USER).await;
        let in_a = accounts.acting_as(&ana).in_team(&a.id);
        let in_b = accounts.acting_as(&bob).in_team(&b.id);
        let invalid = |result| matches!(result, Err(AuthError::Invalid(_)));

        assert!(invalid(in_a.add(&eva.id, DESIGNER).await));
        assert!(invalid(in_a.change_role(&bob.id, DESIGNER).await));
        assert!(in_b.add(&eva.id, DESIGNER).await.unwrap());
        assert!(invalid(in_b.set_roles(&[EDITOR]).await));
        assert!(in_b.remove(&eva.id).await.unwrap());
        assert!(in_b.set_roles(&[EDITOR]).await.unwrap());
        assert!(invalid(in_b.add(&eva.id, DESIGNER).await));

        for unknown in [Role::new("typo"), Role::ADMIN] {
            assert!(invalid(in_a.add(&eva.id, unknown).await));
            assert!(invalid(in_a.set_roles(&[unknown]).await));
        }
        assert!(not_found(in_a.add("nobody", EDITOR).await));
        assert!(invalid(in_a.rename("  ").await));
        assert!(in_a.rename("New").await.unwrap());
    }

    #[actix_web::test]
    async fn deputies_stay_within_their_limits() {
        let (accounts, ana, bob, a, _) = two_teams().await;
        let in_a = accounts.acting_as(&ana).in_team(&a.id);
        assert!(in_a.change_role(&bob.id, DEPUTY).await.unwrap());
        let eva = user(&accounts, "eva", Role::USER).await;
        let bobs = accounts.acting_as(&bob).in_team(&a.id);

        assert!(bobs.add(&eva.id, EDITOR).await.unwrap());
        assert!(bobs.change_role(&eva.id, DEVELOPER).await.unwrap());
        for too_much in [DEPUTY, Role::LEADER] {
            assert!(forbidden(bobs.change_role(&eva.id, too_much).await));
            assert!(forbidden(bobs.change_role(&bob.id, too_much).await));
        }
        assert!(forbidden(bobs.remove(&ana.id).await));
        assert!(forbidden(bobs.change_role(&ana.id, EDITOR).await));
        // Same name, but not the same role
        let fake = Role::new("deputy");
        assert!(forbidden(bobs.change_role(&eva.id, fake).await));
        assert!(bobs.remove(&eva.id).await.unwrap());
        assert!(!bobs.remove(&eva.id).await.unwrap());
    }

    #[actix_web::test]
    async fn a_team_always_has_a_leader() {
        let (accounts, ana, bob, a, _) = two_teams().await;
        let teams = accounts.teams();
        let in_a = accounts.acting_as(&ana).in_team(&a.id);
        assert!(forbidden(teams.leave(&a.id, &ana).await));
        assert!(forbidden(in_a.change_role(&ana.id, EDITOR).await));

        assert!(in_a.change_role(&bob.id, Role::LEADER).await.unwrap());
        // Leaders have no power over each other.
        assert!(forbidden(in_a.remove(&bob.id).await));
        assert!(forbidden(in_a.change_role(&bob.id, EDITOR).await));
        assert!(in_a.change_role(&ana.id, EDITOR).await.unwrap());
        assert!(forbidden(teams.leave(&a.id, &bob).await));
        assert!(teams.leave(&a.id, &ana).await.unwrap());
        assert!(not_found(teams.member(&a.id, &ana).await));

        let in_a = accounts.acting_as(&bob).in_team(&a.id);
        assert!(in_a.delete().await.unwrap());
        assert!(not_found(teams.member(&a.id, &bob).await));
    }

    #[actix_web::test]
    async fn admins_manage_teams_from_the_outside() {
        let (accounts, ana, bob, a, _) = two_teams().await;
        let teams = accounts.teams();
        let admin = user(&accounts, "admin", Role::ADMIN).await;
        assert!(not_found(teams.member(&a.id, &admin).await));

        let page = teams.all(&admin, None, 1).await.unwrap();
        assert_eq!(page, std::slice::from_ref(&a));
        let next = teams.all(&admin, Some(&a.id), 10).await.unwrap();
        assert_eq!(next.len(), 1);
        assert!(forbidden(teams.all(&ana, None, 10).await));

        // The leader is gone, so the admin names another one.
        let acting = accounts.acting_as(&admin).in_team(&a.id);
        assert!(forbidden(acting.remove(&ana.id).await));
        assert!(acting.change_role(&bob.id, Role::LEADER).await.unwrap());
        assert!(acting.remove(&ana.id).await.unwrap());

        // To see the data, they have to appear among the members.
        assert!(acting.add(&admin.id, EDITOR).await.unwrap());
        let member = teams.member(&a.id, &admin).await.unwrap();
        assert!(member.can(EDIT) && !member.can(DRAW));
        assert_eq!(acting.members().await.unwrap().len(), 2);

        let missing = accounts.acting_as(&admin).in_team("nothing");
        assert!(not_found(missing.delete().await));
        let system = accounts.as_system();
        system.change_role(&admin.id, Role::USER).await.unwrap();
        assert!(forbidden(acting.delete().await));
    }

    #[actix_web::test]
    async fn admins_can_enter_if_the_app_wants() {
        let config = AccountsConfig {
            admins_enter_teams: true,
            ..Default::default()
        };
        let accounts = with_config(config);
        let ana = user(&accounts, "ana", Role::USER).await;
        let bob = user(&accounts, "bob", Role::USER).await;
        let admin = user(&accounts, "admin", Role::ADMIN).await;
        let teams = accounts.teams();
        let team = teams.create("A", &[EDITOR], &ana.id).await.unwrap().id;
        assert!(teams.member(&team, &admin).await.unwrap().can(EDIT));
        assert!(not_found(teams.member("nothing", &admin).await));
        assert!(not_found(teams.member(&team, &bob).await));
        // An old token is not enough.
        let system = accounts.as_system();
        system.change_role(&admin.id, Role::USER).await.unwrap();
        assert!(not_found(teams.member(&team, &admin).await));
    }

    #[actix_web::test]
    async fn deleted_users_leave_their_teams() {
        let (accounts, ana, bob, a, _) = two_teams().await;
        let system = accounts.as_system();
        assert!(system.delete_user(&bob.id).await.unwrap());
        let members = accounts.acting_as(&ana).in_team(&a.id).members().await;
        assert_eq!(members.unwrap().len(), 1);
        assert!(accounts.teams().of(&bob.id).await.unwrap().is_empty());

        let eva = user(&accounts, "eva", Role::USER).await;
        let add = system.add_to_team(&a.id, &eva.id, EDITOR).await;
        assert!(add.unwrap());
        assert!(not_found(
            system.add_to_team("nothing", &eva.id, EDITOR).await
        ));
    }

    #[actix_web::test]
    async fn teams_must_be_set_up() {
        let accounts = crate::accounts::test_utils::accounts();
        let ana = user(&accounts, "ana", Role::USER).await;
        assert!(matches!(
            accounts.teams().member("a", &ana).await,
            Err(AuthError::TeamsNotConfigured)
        ));
    }
}
