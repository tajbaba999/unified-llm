//! Who may do what: the single source of truth.
//! Code outside this module asks `role.has(permission)`; it never compares roles.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// A user's role. Deliberately not `PartialEq`: `role == Role::Admin` doesn't compile,
/// so every authorization check has to go through [`Role::has`].
/// (`sqlx::Type` also lets a `Vec<Role>` bind as `user_role[]`, for `role = ANY($1)`.)
#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema, sqlx::Type)]
#[sqlx(type_name = "user_role", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Admin,
    Viewer,
    Member,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub enum Permission {
    #[serde(rename = "users:read")]
    UsersRead,
    #[serde(rename = "users:write")]
    UsersWrite,
    #[serde(rename = "keys:read:own")]
    KeysReadOwn,
    #[serde(rename = "keys:write:own")]
    KeysWriteOwn,
    #[serde(rename = "keys:read:all")]
    KeysReadAll,
    #[serde(rename = "keys:write:all")]
    KeysWriteAll,
    #[serde(rename = "usage:read:own")]
    UsageReadOwn,
    #[serde(rename = "usage:read:all")]
    UsageReadAll,
    #[serde(rename = "models:read")]
    ModelsRead,
    #[serde(rename = "models:write")]
    ModelsWrite,
    #[serde(rename = "settings:write")]
    SettingsWrite,
}

use Permission::*;

impl Permission {
    pub const ALL: &'static [Permission] = &[
        UsersRead,
        UsersWrite,
        KeysReadOwn,
        KeysWriteOwn,
        KeysReadAll,
        KeysWriteAll,
        UsageReadOwn,
        UsageReadAll,
        ModelsRead,
        ModelsWrite,
        SettingsWrite,
    ];
}

impl Role {
    pub const ALL: [Role; 3] = [Role::Admin, Role::Viewer, Role::Member];

    pub fn permissions(&self) -> &'static [Permission] {
        match self {
            Role::Admin => Permission::ALL,
            Role::Viewer => &[
                UsersRead,
                KeysReadAll,
                UsageReadOwn,
                UsageReadAll,
                ModelsRead,
            ],
            Role::Member => &[KeysReadOwn, KeysWriteOwn, UsageReadOwn, ModelsRead],
        }
    }

    pub fn has(&self, p: Permission) -> bool {
        self.permissions().contains(&p)
    }

    /// Every role that grants `p`, for SQL filters like "active users who can manage users".
    pub fn all_with(p: Permission) -> Vec<Role> {
        Role::ALL.into_iter().filter(|r| r.has(p)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_has_every_permission() {
        for p in Permission::ALL {
            assert!(Role::Admin.has(*p), "admin is missing {p:?}");
        }
    }

    #[test]
    fn viewer_is_read_only() {
        assert_eq!(
            Role::Viewer.permissions(),
            &[
                UsersRead,
                KeysReadAll,
                UsageReadOwn,
                UsageReadAll,
                ModelsRead
            ]
        );
    }

    #[test]
    fn member_manages_only_own_keys() {
        assert_eq!(
            Role::Member.permissions(),
            &[KeysReadOwn, KeysWriteOwn, UsageReadOwn, ModelsRead]
        );
        assert!(!Role::Member.has(KeysWriteAll));
        assert!(!Role::Member.has(UsersRead));
    }

    #[test]
    fn only_admins_can_manage_users() {
        let managers = Role::all_with(UsersWrite);
        assert_eq!(managers.len(), 1);
        assert!(matches!(managers[0], Role::Admin));
    }

    #[test]
    fn wire_names_match_the_api_contract() {
        let names: Vec<String> = Permission::ALL
            .iter()
            .map(|p| serde_json::to_string(p).unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "users:read",
                "users:write",
                "keys:read:own",
                "keys:write:own",
                "keys:read:all",
                "keys:write:all",
                "usage:read:own",
                "usage:read:all",
                "models:read",
                "models:write",
                "settings:write",
            ]
            .map(|s| format!("\"{s}\""))
        );
        assert_eq!(serde_json::to_string(&Role::Viewer).unwrap(), "\"viewer\"");
    }
}
