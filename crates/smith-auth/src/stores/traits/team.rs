use async_trait::async_trait;

use crate::stores::types::{NewTeam, StoreError, Team, TeamChange, TeamMember};

/// Where teams and their members are kept.
#[async_trait]
pub trait TeamStore: Send + Sync + 'static {
    /// Stores a team, assigning the ID, `created_at` and `updated_at`.
    async fn create(&self, team: NewTeam) -> Result<Team, StoreError>;

    async fn find(&self, id: &str) -> Result<Option<Team>, StoreError>;

    /// Up to `limit` teams sorted by ID, from the first one after `after`.
    async fn list(&self, after: Option<&str>, limit: usize) -> Result<Vec<Team>, StoreError>;

    /// Applies one change and sets `updated_at`. Returns `false` if there is no such
    /// team.
    async fn update(&self, id: &str, change: TeamChange) -> Result<bool, StoreError>;

    /// Deletes a team, and then its members. Returns `false` if there is no such team.
    async fn delete(&self, id: &str) -> Result<bool, StoreError>;

    /// Stores a member. Returns `false` if the user is in the team already.
    ///
    /// Must be atomic: use a unique index on the team and the user together.
    async fn add_member(&self, member: TeamMember) -> Result<bool, StoreError>;

    async fn find_member(
        &self,
        team_id: &str,
        user_id: &str,
    ) -> Result<Option<TeamMember>, StoreError>;

    /// All members of a team.
    async fn members(&self, team_id: &str) -> Result<Vec<TeamMember>, StoreError>;

    /// The memberships of a user, in all teams.
    async fn memberships(&self, user_id: &str) -> Result<Vec<TeamMember>, StoreError>;

    /// Changes the role of a member if it is still `from`. Returns whether it did.
    ///
    /// Must be atomic, because who may do this depends on the role they had.
    async fn change_role(
        &self,
        team_id: &str,
        user_id: &str,
        from: &str,
        to: &str,
    ) -> Result<bool, StoreError>;

    /// Removes a member if their role is still `role`. Returns whether it did. Atomic
    /// like [`change_role`](Self::change_role).
    async fn remove_member(
        &self,
        team_id: &str,
        user_id: &str,
        role: &str,
    ) -> Result<bool, StoreError>;

    /// Removes a user from all teams.
    async fn remove_user(&self, user_id: &str) -> Result<(), StoreError>;
}
