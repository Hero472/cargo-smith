use async_trait::async_trait;
use futures::TryStreamExt;
use mongodb::{
    Collection,
    bson::{DateTime, Document, doc, oid::ObjectId},
    error::{ErrorKind, WriteFailure},
    options::IndexOptions,
};
use serde::{Deserialize, Serialize};
use smith_auth::{NewTeam, StoreError, Team, TeamChange, TeamMember, TeamStore};

use super::{DUPLICATE_KEY, Db, create_index, store_error};
use crate::database::DbError;

/// Keeps teams in the `auth_teams` collection, and who is in them in
/// `auth_team_members`.
#[derive(Clone)]
pub struct MongoTeams {
    teams: Collection<TeamDocument>,
    members: Collection<MemberDocument>,
}

#[derive(Serialize, Deserialize)]
struct TeamDocument {
    #[serde(rename = "_id")]
    id: ObjectId,
    name: String,
    roles: Vec<String>,
    created_at: DateTime,
    updated_at: DateTime,
}

#[derive(Serialize, Deserialize)]
struct MemberDocument {
    team_id: String,
    user_id: String,
    role: String,
    joined_at: DateTime,
}

impl MongoTeams {
    /// Opens the collections and creates their indexes.
    pub async fn new(db: &Db) -> Result<Self, DbError> {
        let database = db.client.database(&db.db_name);
        let members = database.collection("auth_team_members");
        let unique = IndexOptions::builder().unique(true).build();
        create_index(&members, doc! { "team_id": 1, "user_id": 1 }, unique).await?;
        create_index(&members, doc! { "user_id": 1 }, IndexOptions::default()).await?;
        Ok(Self {
            teams: database.collection("auth_teams"),
            members,
        })
    }

    async fn find_members(&self, filter: Document) -> Result<Vec<TeamMember>, StoreError> {
        let members = self.members.find(filter).await.map_err(store_error)?;
        let members: Vec<_> = members.try_collect().await.map_err(store_error)?;
        Ok(members.into_iter().map(Into::into).collect())
    }
}

impl From<TeamDocument> for Team {
    fn from(team: TeamDocument) -> Self {
        Self {
            id: team.id.to_hex(),
            name: team.name,
            roles: team.roles,
            created_at: team.created_at.to_system_time(),
            updated_at: team.updated_at.to_system_time(),
        }
    }
}

impl From<MemberDocument> for TeamMember {
    fn from(member: MemberDocument) -> Self {
        Self {
            team_id: member.team_id,
            user_id: member.user_id,
            role: member.role,
            joined_at: member.joined_at.to_system_time(),
        }
    }
}

#[async_trait]
impl TeamStore for MongoTeams {
    async fn create(&self, team: NewTeam) -> Result<Team, StoreError> {
        let now = DateTime::now();
        let team = TeamDocument {
            id: ObjectId::new(),
            name: team.name,
            roles: team.roles,
            created_at: now,
            updated_at: now,
        };
        self.teams.insert_one(&team).await.map_err(store_error)?;
        Ok(team.into())
    }

    async fn find(&self, id: &str) -> Result<Option<Team>, StoreError> {
        let Ok(id) = ObjectId::parse_str(id) else {
            return Ok(None);
        };
        let team = self.teams.find_one(doc! { "_id": id }).await;
        Ok(team.map_err(store_error)?.map(Into::into))
    }

    async fn list(&self, after: Option<&str>, limit: usize) -> Result<Vec<Team>, StoreError> {
        // MongoDB takes 0 as no limit.
        if limit == 0 {
            return Ok(Vec::new());
        }
        let filter = match after.map(ObjectId::parse_str) {
            None => doc! {},
            Some(Ok(id)) => doc! { "_id": { "$gt": id } },
            Some(Err(_)) => return Ok(Vec::new()),
        };
        let teams = self.teams.find(filter).sort(doc! { "_id": 1 });
        let teams = teams.limit(i64::try_from(limit).unwrap_or(i64::MAX)).await;
        let teams: Vec<_> = teams
            .map_err(store_error)?
            .try_collect()
            .await
            .map_err(store_error)?;
        Ok(teams.into_iter().map(Into::into).collect())
    }

    async fn update(&self, id: &str, change: TeamChange) -> Result<bool, StoreError> {
        let Ok(id) = ObjectId::parse_str(id) else {
            return Ok(false);
        };
        let mut fields = match change {
            TeamChange::Name(name) => doc! { "name": name },
            TeamChange::Roles(roles) => doc! { "roles": roles },
        };
        fields.insert("updated_at", DateTime::now());
        let update = doc! { "$set": fields };
        let result = self.teams.update_one(doc! { "_id": id }, update).await;
        Ok(result.map_err(store_error)?.matched_count > 0)
    }

    async fn delete(&self, id: &str) -> Result<bool, StoreError> {
        let Ok(object_id) = ObjectId::parse_str(id) else {
            return Ok(false);
        };
        let result = self.teams.delete_one(doc! { "_id": object_id }).await;
        let found = result.map_err(store_error)?.deleted_count > 0;
        // Also if the team is gone, in case an earlier attempt stopped halfway.
        let members = self.members.delete_many(doc! { "team_id": id }).await;
        members.map_err(store_error)?;
        Ok(found)
    }

    async fn add_member(&self, member: TeamMember) -> Result<bool, StoreError> {
        let member = MemberDocument {
            team_id: member.team_id,
            user_id: member.user_id,
            role: member.role,
            joined_at: DateTime::from_system_time(member.joined_at),
        };
        match self.members.insert_one(member).await {
            Ok(_) => Ok(true),
            Err(err) => match err.kind.as_ref() {
                ErrorKind::Write(WriteFailure::WriteError(e)) if e.code == DUPLICATE_KEY => {
                    Ok(false)
                }
                _ => Err(store_error(err)),
            },
        }
    }

    async fn find_member(
        &self,
        team_id: &str,
        user_id: &str,
    ) -> Result<Option<TeamMember>, StoreError> {
        let filter = doc! { "team_id": team_id, "user_id": user_id };
        let member = self.members.find_one(filter).await;
        Ok(member.map_err(store_error)?.map(Into::into))
    }

    async fn members(&self, team_id: &str) -> Result<Vec<TeamMember>, StoreError> {
        self.find_members(doc! { "team_id": team_id }).await
    }

    async fn memberships(&self, user_id: &str) -> Result<Vec<TeamMember>, StoreError> {
        self.find_members(doc! { "user_id": user_id }).await
    }

    async fn change_role(
        &self,
        team_id: &str,
        user_id: &str,
        from: &str,
        to: &str,
    ) -> Result<bool, StoreError> {
        let current = doc! { "team_id": team_id, "user_id": user_id, "role": from };
        let update = doc! { "$set": { "role": to } };
        let result = self.members.update_one(current, update).await;
        Ok(result.map_err(store_error)?.matched_count > 0)
    }

    async fn remove_member(
        &self,
        team_id: &str,
        user_id: &str,
        role: &str,
    ) -> Result<bool, StoreError> {
        let current = doc! { "team_id": team_id, "user_id": user_id, "role": role };
        let result = self.members.delete_one(current).await;
        Ok(result.map_err(store_error)?.deleted_count > 0)
    }

    async fn remove_user(&self, user_id: &str) -> Result<(), StoreError> {
        let result = self.members.delete_many(doc! { "user_id": user_id }).await;
        result.map(|_| ()).map_err(store_error)
    }
}
