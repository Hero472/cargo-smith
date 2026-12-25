/// Something that only some users may do.
///
/// Define your own as constants, and give them to a [`Role`](crate::Role):
///
/// ```
/// use smith_auth::Permission;
///
/// const EDIT_POSTS: Permission = Permission::new("edit_posts");
/// ```
///
/// Admins have all permissions. One that you give to no role is only for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Permission(&'static str);

impl Permission {
    /// To see the data of other users. For your own pages, nothing here checks it.
    pub const VIEW_USERS: Self = Self("view_users");
    /// To create users with [`ActingAs::create_user`](crate::ActingAs::create_user).
    pub const CREATE_USERS: Self = Self("create_users");
    /// To block and unblock users.
    pub const BLOCK_USERS: Self = Self("block_users");
    /// To delete users.
    pub const DELETE_USERS: Self = Self("delete_users");
    /// To change the role of users.
    pub const CHANGE_ROLES: Self = Self("change_roles");
    /// To turn off two-factor login for users who lost their phone.
    pub const DISABLE_TWO_FACTOR: Self = Self("disable_two_factor");

    /// To manage all teams of the app without being in them. Part of a role of the app.
    pub const MANAGE_TEAMS: Self = Self("manage_teams");
    /// To add, promote and remove members. Part of a role in a team.
    pub const MANAGE_MEMBERS: Self = Self("manage_members");
    /// To change the name and roles of a team. Part of a role in a team.
    pub const EDIT_TEAM: Self = Self("edit_team");

    /// The name must be unique, because it is what tokens contain.
    pub const fn new(name: &'static str) -> Self {
        Self(name)
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }
}
