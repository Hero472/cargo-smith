use std::time::SystemTime;

use async_trait::async_trait;
use uuid::Uuid;

use super::SqlStore;
use super::values::{Row, params, unexpected};
use crate::stores::{NewTeam, StoreError, Team, TeamChange, TeamMember, TeamStore};

const TEAMS: &str = "SELECT id, name, roles, created_at, updated_at FROM auth_teams";
const MEMBERS: &str = "SELECT team_id, user_id, role, joined_at FROM auth_team_members";

fn read_team(mut row: Row) -> Result<Team, StoreError> {
    Ok(Team {
        id: row.text()?,
        name: row.text()?,
        roles: serde_json::from_str(&row.text()?).map_err(|_| unexpected())?,
        created_at: row.time()?,
        updated_at: row.time()?,
    })
}

fn read_member(mut row: Row) -> Result<TeamMember, StoreError> {
    Ok(TeamMember {
        team_id: row.text()?,
        user_id: row.text()?,
        role: row.text()?,
        joined_at: row.time()?,
    })
}

fn to_json(roles: &[String]) -> Result<String, StoreError> {
    serde_json::to_string(roles).map_err(|e| StoreError::Other(e.to_string()))
}

#[async_trait]
impl TeamStore for SqlStore {
    async fn create(&self, team: NewTeam) -> Result<Team, StoreError> {
        let now = SystemTime::now();
        let team = Team {
            id: Uuid::now_v7().to_string(),
            name: team.name,
            roles: team.roles,
            created_at: now,
            updated_at: now,
        };
        let sql = "INSERT INTO auth_teams (id, name, roles, created_at, updated_at) \
            VALUES ($1, $2, $3, $4, $4)";
        let params = params![&*team.id, &*team.name, to_json(&team.roles)?, now];
        self.db.execute(sql, params).await?;
        Ok(team)
    }

    async fn find(&self, id: &str) -> Result<Option<Team>, StoreError> {
        let sql = format!("{TEAMS} WHERE id = $1");
        let row = self.db.query_one(&sql, params![id]).await?;
        row.map(read_team).transpose()
    }

    async fn list(&self, after: Option<&str>, limit: usize) -> Result<Vec<Team>, StoreError> {
        let sql = format!("{TEAMS} WHERE id > $1 ORDER BY id LIMIT $2");
        let limit = u64::try_from(limit).unwrap_or(u64::MAX);
        // Every ID comes after an empty text.
        let rows = self.db.query(&sql, params![after.unwrap_or(""), limit]);
        rows.await?.into_iter().map(read_team).collect()
    }

    async fn update(&self, id: &str, change: TeamChange) -> Result<bool, StoreError> {
        let (column, value) = match change {
            TeamChange::Name(name) => ("name", name),
            TeamChange::Roles(roles) => ("roles", to_json(&roles)?),
        };
        let sql = format!("UPDATE auth_teams SET {column} = $2, updated_at = $3 WHERE id = $1");
        let params = params![id, value, SystemTime::now()];
        Ok(self.db.execute(&sql, params).await? > 0)
    }

    async fn delete(&self, id: &str) -> Result<bool, StoreError> {
        let sql = "DELETE FROM auth_teams WHERE id = $1";
        let deleted = self.db.execute(sql, params![id]).await? > 0;
        let sql = "DELETE FROM auth_team_members WHERE team_id = $1";
        self.db.execute(sql, params![id]).await?;
        Ok(deleted)
    }

    async fn add_member(&self, member: TeamMember) -> Result<bool, StoreError> {
        let sql = "INSERT INTO auth_team_members (team_id, user_id, role, joined_at) \
            VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING";
        let params = params![
            member.team_id,
            member.user_id,
            member.role,
            member.joined_at
        ];
        Ok(self.db.execute(sql, params).await? > 0)
    }

    async fn find_member(
        &self,
        team_id: &str,
        user_id: &str,
    ) -> Result<Option<TeamMember>, StoreError> {
        let sql = format!("{MEMBERS} WHERE team_id = $1 AND user_id = $2");
        let row = self.db.query_one(&sql, params![team_id, user_id]).await?;
        row.map(read_member).transpose()
    }

    async fn members(&self, team_id: &str) -> Result<Vec<TeamMember>, StoreError> {
        let sql = format!("{MEMBERS} WHERE team_id = $1 ORDER BY joined_at, user_id");
        let rows = self.db.query(&sql, params![team_id]).await?;
        rows.into_iter().map(read_member).collect()
    }

    async fn memberships(&self, user_id: &str) -> Result<Vec<TeamMember>, StoreError> {
        let sql = format!("{MEMBERS} WHERE user_id = $1 ORDER BY joined_at, team_id");
        let rows = self.db.query(&sql, params![user_id]).await?;
        rows.into_iter().map(read_member).collect()
    }

    async fn change_role(
        &self,
        team_id: &str,
        user_id: &str,
        from: &str,
        to: &str,
    ) -> Result<bool, StoreError> {
        let sql = "UPDATE auth_team_members SET role = $4 \
            WHERE team_id = $1 AND user_id = $2 AND role = $3";
        let params = params![team_id, user_id, from, to];
        Ok(self.db.execute(sql, params).await? > 0)
    }

    async fn remove_member(
        &self,
        team_id: &str,
        user_id: &str,
        role: &str,
    ) -> Result<bool, StoreError> {
        let sql = "DELETE FROM auth_team_members \
            WHERE team_id = $1 AND user_id = $2 AND role = $3";
        let params = params![team_id, user_id, role];
        Ok(self.db.execute(sql, params).await? > 0)
    }

    async fn remove_user(&self, user_id: &str) -> Result<(), StoreError> {
        let sql = "DELETE FROM auth_team_members WHERE user_id = $1";
        self.db.execute(sql, params![user_id]).await?;
        Ok(())
    }
}
