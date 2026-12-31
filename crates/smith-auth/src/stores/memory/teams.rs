use std::sync::Mutex;
use std::time::SystemTime;

use async_trait::async_trait;
use uuid::Uuid;

use crate::common::lock;
use crate::stores::{NewTeam, StoreError, Team, TeamChange, TeamMember, TeamStore};

/// A [`TeamStore`] that keeps teams in memory.
#[derive(Default)]
pub struct MemoryTeams(Mutex<Teams>);

#[derive(Default)]
struct Teams {
    /// Sorted by ID, because newer IDs are greater.
    teams: Vec<Team>,
    members: Vec<TeamMember>,
}

impl Teams {
    fn position(&self, team_id: &str, user_id: &str) -> Option<usize> {
        let mut members = self.members.iter();
        members.position(|m| m.team_id == team_id && m.user_id == user_id)
    }
}

#[async_trait]
impl TeamStore for MemoryTeams {
    async fn create(&self, team: NewTeam) -> Result<Team, StoreError> {
        let now = SystemTime::now();
        let mut stored = lock(&self.0);
        let team = Team {
            id: Uuid::now_v7().to_string(),
            name: team.name,
            roles: team.roles,
            created_at: now,
            updated_at: now,
        };
        stored.teams.push(team.clone());
        Ok(team)
    }

    async fn find(&self, id: &str) -> Result<Option<Team>, StoreError> {
        let stored = lock(&self.0);
        Ok(stored.teams.iter().find(|team| team.id == id).cloned())
    }

    async fn list(&self, after: Option<&str>, limit: usize) -> Result<Vec<Team>, StoreError> {
        let stored = lock(&self.0);
        let teams = stored.teams.iter();
        let teams = teams.filter(|team| after.is_none_or(|after| *team.id > *after));
        Ok(teams.take(limit).cloned().collect())
    }

    async fn update(&self, id: &str, change: TeamChange) -> Result<bool, StoreError> {
        let mut stored = lock(&self.0);
        let Some(team) = stored.teams.iter_mut().find(|team| team.id == id) else {
            return Ok(false);
        };
        match change {
            TeamChange::Name(name) => team.name = name,
            TeamChange::Roles(roles) => team.roles = roles,
        }
        team.updated_at = SystemTime::now();
        Ok(true)
    }

    async fn delete(&self, id: &str) -> Result<bool, StoreError> {
        let mut stored = lock(&self.0);
        let before = stored.teams.len();
        stored.teams.retain(|team| team.id != id);
        stored.members.retain(|member| member.team_id != id);
        Ok(stored.teams.len() < before)
    }

    async fn add_member(&self, member: TeamMember) -> Result<bool, StoreError> {
        let mut stored = lock(&self.0);
        let found = stored.position(&member.team_id, &member.user_id);
        if found.is_none() {
            stored.members.push(member);
        }
        Ok(found.is_none())
    }

    async fn find_member(
        &self,
        team_id: &str,
        user_id: &str,
    ) -> Result<Option<TeamMember>, StoreError> {
        let stored = lock(&self.0);
        let position = stored.position(team_id, user_id);
        Ok(position.map(|i| stored.members[i].clone()))
    }

    async fn members(&self, team_id: &str) -> Result<Vec<TeamMember>, StoreError> {
        let stored = lock(&self.0);
        let members = stored.members.iter().filter(|m| m.team_id == team_id);
        Ok(members.cloned().collect())
    }

    async fn memberships(&self, user_id: &str) -> Result<Vec<TeamMember>, StoreError> {
        let stored = lock(&self.0);
        let members = stored.members.iter().filter(|m| m.user_id == user_id);
        Ok(members.cloned().collect())
    }

    async fn change_role(
        &self,
        team_id: &str,
        user_id: &str,
        from: &str,
        to: &str,
    ) -> Result<bool, StoreError> {
        let mut stored = lock(&self.0);
        match stored.position(team_id, user_id) {
            Some(i) if stored.members[i].role == from => {
                stored.members[i].role = to.to_string();
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn remove_member(
        &self,
        team_id: &str,
        user_id: &str,
        role: &str,
    ) -> Result<bool, StoreError> {
        let mut stored = lock(&self.0);
        match stored.position(team_id, user_id) {
            Some(i) if stored.members[i].role == role => {
                stored.members.remove(i);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn remove_user(&self, user_id: &str) -> Result<(), StoreError> {
        lock(&self.0).members.retain(|m| m.user_id != user_id);
        Ok(())
    }
}
