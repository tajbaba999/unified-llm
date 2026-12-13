use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema, sqlx::Type)]
#[sqlx(type_name = "user_role", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum Role {
    ProxyAdmin,
    /// Sees all users, teams, keys and spend; changes nothing
    ProxyAdminViewer,
    /// Manages own keys, calls models, sees own spend
    InternalUser,
    /// Sees own keys and spend only
    InternalUserViewer,
}

/// Role inside one team. Team admins manage that team's members and keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema, sqlx::Type)]
#[sqlx(type_name = "team_role", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum TeamRole {
    TeamAdmin,
    Member,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub enum Permission {
    #[serde(rename = "users:read")]
    UsersRead,
    #[serde(rename = "users:write")]
    UsersWrite,
    #[serde(rename = "teams:read")]
    TeamsRead,
    #[serde(rename = "teams:write")]
    TeamsWrite,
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
    #[serde(rename = "models:use")]
    ModelsUse,
    #[serde(rename = "settings:read")]
    SettingsRead,
    #[serde(rename = "settings:write")]
    SettingsWrite,
    #[serde(rename = "audit:read")]
    AuditRead,
}

use Permission::*;

impl Permission {
    pub const ALL: &'static [Permission] = &[
        UsersRead,
        UsersWrite,
        TeamsRead,
        TeamsWrite,
        KeysReadOwn,
        KeysWriteOwn,
        KeysReadAll,
        KeysWriteAll,
        UsageReadOwn,
        UsageReadAll,
        ModelsUse,
        SettingsRead,
        SettingsWrite,
        AuditRead,
    ];
}

impl Role {
    pub const ALL: [Role; 4] = [
        Role::ProxyAdmin,
        Role::ProxyAdminViewer,
        Role::InternalUser,
        Role::InternalUserViewer,
    ];

    pub fn permissions(&self) -> &'static [Permission] {
        match self {
            Role::ProxyAdmin => Permission::ALL,
            Role::ProxyAdminViewer => &[
                UsersRead,
                TeamsRead,
                KeysReadOwn,
                KeysReadAll,
                UsageReadOwn,
                UsageReadAll,
                SettingsRead,
                AuditRead,
            ],
            Role::InternalUser => &[KeysReadOwn, KeysWriteOwn, UsageReadOwn, ModelsUse],
            Role::InternalUserViewer => &[KeysReadOwn, UsageReadOwn],
        }
    }

    pub fn has(&self, p: Permission) -> bool {
        self.permissions().contains(&p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_admin_has_everything() {
        for p in Permission::ALL {
            assert!(Role::ProxyAdmin.has(*p), "proxy_admin is missing {p:?}");
        }
    }

    #[test]
    fn viewers_change_nothing() {
        for role in [Role::ProxyAdminViewer, Role::InternalUserViewer] {
            for p in [
                UsersWrite,
                TeamsWrite,
                KeysWriteOwn,
                KeysWriteAll,
                SettingsWrite,
            ] {
                assert!(!role.has(p), "{role:?} must not have {p:?}");
            }
        }
    }

    #[test]
    fn internal_users_manage_only_their_own_keys() {
        assert!(Role::InternalUser.has(KeysWriteOwn));
        assert!(!Role::InternalUser.has(KeysWriteAll));
        assert!(!Role::InternalUser.has(UsersRead));
    }

    #[test]
    fn wire_names() {
        assert_eq!(serde_json::to_string(&ModelsUse).unwrap(), "\"models:use\"");
        assert_eq!(serde_json::to_string(&AuditRead).unwrap(), "\"audit:read\"");
        assert_eq!(
            serde_json::to_string(&Role::ProxyAdminViewer).unwrap(),
            "\"proxy_admin_viewer\""
        );
    }
}
