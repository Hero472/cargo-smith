use super::Permission;

/// What a user is in the app, such as an editor.
///
/// Every app has [`SUPER_ADMIN`](Self::SUPER_ADMIN), [`ADMIN`](Self::ADMIN) and
/// [`USER`](Self::USER). Define your own as constants, and register them with
/// [`Accounts::with_roles`](crate::Accounts::with_roles):
///
/// ```
/// use smith_auth::{Permission, Role};
///
/// const EDIT_POSTS: Permission = Permission::new("edit_posts");
/// const DEPLOY: Permission = Permission::new("deploy");
///
/// const EDITOR: Role = Role::new("editor").can(&[EDIT_POSTS, Permission::BLOCK_USERS]);
/// const DEVELOPER: Role = Role::new("developer").can(&[DEPLOY]);
/// const TEAM_LEAD: Role = Role::new("team_lead")
///     .can(&[EDIT_POSTS, DEPLOY, Permission::BLOCK_USERS, Permission::CHANGE_ROLES])
///     .manages(&[EDITOR, DEVELOPER]);
/// ```
///
/// Permissions say *what* someone can do. Whom they can do it to is separate: your
/// own roles only have power over users with the [`USER`](Self::USER) role and the
/// roles they [`manage`](Self::manages).
///
/// The user is stored with the name of the role, so do not rename one in use.
#[derive(Debug, Clone, Copy)]
pub struct Role {
    name: &'static str,
    permissions: &'static [Permission],
    manages: &'static [Role],
}

impl Role {
    /// Can do everything, and is the only one with power over admins.
    pub const SUPER_ADMIN: Self = Self::built_in("super_admin");
    /// Can do everything, except to admins and super admins.
    pub const ADMIN: Self = Self::built_in("admin");
    /// Has no permissions. New accounts get it.
    pub const USER: Self = Self::built_in("user");

    /// Can do everything in one team, except to other leaders. Only for
    /// [teams](crate::Teams), where it always exists.
    pub const LEADER: Self = Self::built_in("leader");

    /// A role without permissions.
    ///
    /// # Panics
    /// If the name is empty or that of a built-in role. In a constant, this is an
    /// error when compiling:
    ///
    /// ```compile_fail,E0080
    /// const FAKE: smith_auth::Role = smith_auth::Role::new("admin");
    /// # fn main() { let _ = FAKE; }
    /// ```
    pub const fn new(name: &'static str) -> Self {
        assert!(!name.is_empty(), "a role needs a name");
        assert!(
            !equal(name, Self::SUPER_ADMIN.name)
                && !equal(name, Self::ADMIN.name)
                && !equal(name, Self::USER.name)
                && !equal(name, Self::LEADER.name),
            "this role is built in"
        );
        Self::built_in(name)
    }

    const fn built_in(name: &'static str) -> Self {
        Self {
            name,
            permissions: &[],
            manages: &[],
        }
    }

    /// Sets what the role can do.
    pub const fn can(mut self, permissions: &'static [Permission]) -> Self {
        self.permissions = permissions;
        self
    }

    /// Sets the roles it has power over, besides [`USER`](Self::USER). It still needs
    /// the permission for each action, and never has power over admins.
    pub const fn manages(mut self, roles: &'static [Role]) -> Self {
        self.manages = roles;
        self
    }

    pub(crate) fn has(&self, permission: Permission) -> bool {
        self.permissions.contains(&permission)
    }

    /// Whether it manages the role `other`.
    pub(crate) fn is_above(&self, other: &str) -> bool {
        self.manages.iter().any(|role| role.name == other)
    }

    /// Whether `other` can do nothing that this role cannot.
    pub(crate) fn covers(&self, other: Self) -> bool {
        other.permissions.iter().all(|p| self.has(*p))
            && other.manages.iter().all(|role| self.is_above(role.name))
    }

    pub(crate) fn permission_names(&self) -> Vec<String> {
        let names = self.permissions.iter().map(|p| p.as_str().to_string());
        names.collect()
    }

    /// The name, as stored and in tokens.
    pub const fn as_str(&self) -> &'static str {
        self.name
    }
}

/// Roles are the same if their names are.
impl PartialEq for Role {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl Eq for Role {}

/// `==` for constants.
const fn equal(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}
