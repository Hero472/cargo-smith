# Teams

A user can have a different role in each team: leader of one, editor in the next. Those roles count **only in
that team**, and are apart from the [roles of the app](roles.md).

If your app has no groups, companies or workspaces, you do not need this.

## Set up

List every role that any team can use:

```rust
use smith_auth::{AccountsBuilder, MemoryTeams, Permission, Role};

const EDIT_POSTS: Permission = Permission::new("edit_posts");
const EDIT_IMAGES: Permission = Permission::new("edit_images");

const EDITOR: Role = Role::new("editor").can(&[EDIT_POSTS]);
const DESIGNER: Role = Role::new("designer").can(&[EDIT_IMAGES]);

fn set_up(accounts: AccountsBuilder) -> AccountsBuilder {
    accounts.with_teams(MemoryTeams::default(), &[EDITOR, DESIGNER])
}
```

Every team also has a `Role::LEADER`, who can do everything in it.

## Use

```rust
use smith_auth::{Accounts, AuthError, CurrentUser, Permission, Role};

const EDIT_POSTS: Permission = Permission::new("edit_posts");
const EDITOR: Role = Role::new("editor").can(&[EDIT_POSTS]);

/// Whoever creates a team leads it. This team has editors, but no designers.
async fn create(accounts: &Accounts, user: &CurrentUser) -> Result<String, AuthError> {
    let team = accounts.teams().create("Blog", &[EDITOR], &user.id).await?;
    Ok(team.id)
}

/// Any route that belongs to a team starts like this.
async fn edit(accounts: &Accounts, user: &CurrentUser, team_id: &str) -> Result<(), AuthError> {
    let member = accounts.teams().member(team_id, user).await?; // or 404
    member.require(EDIT_POSTS)?; // or 403
    // Now load the posts of `member.team_id`, and only those.
    Ok(())
}

/// Only if the user may do this in the team.
async fn change(
    accounts: &Accounts,
    user: &CurrentUser,
    team_id: &str,
    other_id: &str,
) -> Result<(), AuthError> {
    let team = accounts.acting_as(user).in_team(team_id);
    team.add(other_id, EDITOR).await?;
    team.change_role(other_id, Role::LEADER).await?;
    team.rename("Our blog").await?;
    let members = team.members().await?;
    assert!(!members.is_empty());
    Ok(())
}
```

**`user.require` asks about the app, and `member.require` about the team.** Do not mix them up.

## Who can do what

| | |
|---|---|
| `Role::LEADER` | Everything, except remove or demote other leaders |
| Your roles with `MANAGE_MEMBERS` | Add, change and remove members with the roles they `manages` |
| Your roles with `EDIT_TEAM` | Change the name and roles of the team |
| Admins of the app, and app roles with `MANAGE_TEAMS` | All of the above in every team, but **not see its data** |

An admin who needs to see the data adds themselves, and then everyone in the team can see that. With
`admins_enter_teams: true` in the [settings](accounts.md#settings), they are leaders everywhere instead.

## Good to know

- `create` and `find` do not check who asks. Decide in your handler who may create teams.
- `accounts.teams().of(&user.id)` lists the teams of a user, and `leave` takes them out of one.
- The last leader cannot leave before naming another.
- Whoever is removed is out at once, also with JWTs, because `member` asks the database.
- There are no invitations yet, and `add` does not ask the new member. You can save invitations yourself, and
  call `accounts.as_system().add_to_team(...)` when someone accepts.
