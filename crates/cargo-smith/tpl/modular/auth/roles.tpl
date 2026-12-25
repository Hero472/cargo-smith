//! The roles of this app. `SUPER_ADMIN`, `ADMIN` and `USER` always exist.
//!
//! ```
//! const EDIT_POSTS: Permission = Permission::new("edit_posts");
//! const EDITOR: Role = Role::new("editor").can(&[EDIT_POSTS, Permission::BLOCK_USERS]);
//! ```
//!
//! Then check it in a handler with `user.require(EDIT_POSTS)?`.

use cargo_smith::Role;

/// Add your roles here, such as `&[EDITOR]`.
pub const ROLES: &[Role] = &[];
