use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::CoreError;

/// Fine-grained permissions. Roles are just named sets of these, so custom
/// roles can be introduced later without touching endpoint code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    ProjectManage,
    MembersRead,
    MembersManage,
    ProvidersRead,
    ProvidersWrite,
    AgentsRead,
    AgentsManage,
    AgentsDetailsRead,
    AgentsMetricsRead,
    ResourcesRead,
    ResourcesLogsRead,
    ResourcesControl,
    ConsoleAccess,
    FilesRead,
    FilesWrite,
    AuditRead,
}

impl Permission {
    pub const ALL: &'static [Permission] = &[
        Permission::ProjectManage,
        Permission::MembersRead,
        Permission::MembersManage,
        Permission::ProvidersRead,
        Permission::ProvidersWrite,
        Permission::AgentsRead,
        Permission::AgentsManage,
        Permission::AgentsDetailsRead,
        Permission::AgentsMetricsRead,
        Permission::ResourcesRead,
        Permission::ResourcesLogsRead,
        Permission::ResourcesControl,
        Permission::ConsoleAccess,
        Permission::FilesRead,
        Permission::FilesWrite,
        Permission::AuditRead,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Permission::ProjectManage => "project.manage",
            Permission::MembersRead => "members.read",
            Permission::MembersManage => "members.manage",
            Permission::ProvidersRead => "providers.read",
            Permission::ProvidersWrite => "providers.write",
            Permission::AgentsRead => "agents.read",
            Permission::AgentsManage => "agents.manage",
            Permission::AgentsDetailsRead => "agents.details.read",
            Permission::AgentsMetricsRead => "agents.metrics.read",
            Permission::ResourcesRead => "resources.read",
            Permission::ResourcesLogsRead => "resources.logs.read",
            Permission::ResourcesControl => "resources.control",
            Permission::ConsoleAccess => "console.access",
            Permission::FilesRead => "files.read",
            Permission::FilesWrite => "files.write",
            Permission::AuditRead => "audit.read",
        }
    }
}

impl FromStr for Permission {
    type Err = CoreError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        for permission in Permission::ALL {
            if permission.as_str() == value {
                return Ok(*permission);
            }
        }
        match value {
            "project_manage" => Ok(Permission::ProjectManage),
            "members_read" => Ok(Permission::MembersRead),
            "members_manage" => Ok(Permission::MembersManage),
            "providers_read" => Ok(Permission::ProvidersRead),
            "providers_write" => Ok(Permission::ProvidersWrite),
            "agents_read" => Ok(Permission::AgentsRead),
            "agents_manage" => Ok(Permission::AgentsManage),
            "agents_details_read" => Ok(Permission::AgentsDetailsRead),
            "agents_metrics_read" => Ok(Permission::AgentsMetricsRead),
            "resources_read" => Ok(Permission::ResourcesRead),
            "resources_logs_read" => Ok(Permission::ResourcesLogsRead),
            "resources_control" => Ok(Permission::ResourcesControl),
            "console_access" => Ok(Permission::ConsoleAccess),
            "files_read" => Ok(Permission::FilesRead),
            "files_write" => Ok(Permission::FilesWrite),
            "audit_read" => Ok(Permission::AuditRead),
            other => Err(CoreError::validation(format!(
                "unknown permission: {other}"
            ))),
        }
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Built-in project roles. Stored as a lowercase string in the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Owner,
    Admin,
    Operator,
    Viewer,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Admin => "admin",
            Role::Operator => "operator",
            Role::Viewer => "viewer",
        }
    }

    pub fn permissions(self) -> &'static [Permission] {
        match self {
            Role::Owner => Permission::ALL,
            Role::Admin => &[
                Permission::MembersRead,
                Permission::MembersManage,
                Permission::ProvidersRead,
                Permission::ProvidersWrite,
                Permission::AgentsRead,
                Permission::AgentsManage,
                Permission::AgentsDetailsRead,
                Permission::AgentsMetricsRead,
                Permission::ResourcesRead,
                Permission::ResourcesLogsRead,
                Permission::ResourcesControl,
                Permission::ConsoleAccess,
                Permission::FilesRead,
                Permission::FilesWrite,
                Permission::AuditRead,
            ],
            Role::Operator => &[
                Permission::MembersRead,
                Permission::ProvidersRead,
                Permission::AgentsRead,
                Permission::AgentsDetailsRead,
                Permission::AgentsMetricsRead,
                Permission::ResourcesRead,
                Permission::ResourcesLogsRead,
                Permission::ResourcesControl,
                Permission::ConsoleAccess,
                Permission::FilesRead,
                Permission::FilesWrite,
            ],
            Role::Viewer => &[
                Permission::ProvidersRead,
                Permission::AgentsRead,
                Permission::AgentsDetailsRead,
                Permission::AgentsMetricsRead,
                Permission::ResourcesRead,
                Permission::ResourcesLogsRead,
                Permission::FilesRead,
            ],
        }
    }

    pub fn has(self, permission: Permission) -> bool {
        self.permissions().contains(&permission)
    }

    /// Whether this role may assign `role` to a project member or invitation.
    /// Only owners can grant ownership; admins can grant any non-owner role.
    pub fn can_assign(self, role: Role) -> bool {
        match self {
            Role::Owner => true,
            Role::Admin => role != Role::Owner,
            Role::Operator | Role::Viewer => false,
        }
    }

    /// Whether this role may change or remove a member holding `target`.
    pub fn can_manage_member(self, target: Role) -> bool {
        match self {
            Role::Owner => true,
            Role::Admin => target != Role::Owner,
            Role::Operator | Role::Viewer => false,
        }
    }
}

/// A single firewall-style permission override for a project member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionRule {
    pub permission: Permission,
    pub effect: RuleEffect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleEffect {
    Allow,
    Deny,
}

/// Compute the permissions a role and ordered override rules grant.
/// Owner keeps full access so a project can never lock itself out.
/// Later rules override earlier rules for the same permission.
pub fn effective_permissions(role: Role, rules: &[PermissionRule]) -> Vec<Permission> {
    if role == Role::Owner {
        return Permission::ALL.to_vec();
    }
    let mut granted = vec![false; Permission::ALL.len()];
    let index = |permission: Permission| {
        Permission::ALL
            .iter()
            .position(|candidate| *candidate == permission)
            .expect("all permissions are listed")
    };
    for permission in role.permissions() {
        granted[index(*permission)] = true;
    }
    for rule in rules {
        granted[index(rule.permission)] = rule.effect == RuleEffect::Allow;
    }
    Permission::ALL
        .iter()
        .enumerate()
        .filter_map(|(i, permission)| granted[i].then_some(*permission))
        .collect()
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Role {
    type Err = CoreError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "owner" => Ok(Role::Owner),
            "admin" => Ok(Role::Admin),
            "operator" => Ok(Role::Operator),
            "viewer" => Ok(Role::Viewer),
            other => Err(CoreError::validation(format!("unknown role: {other}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_has_all_permissions() {
        for p in Permission::ALL {
            assert!(Role::Owner.has(*p));
        }
    }

    #[test]
    fn viewer_cannot_control_or_manage() {
        assert!(!Role::Viewer.has(Permission::MembersRead));
        assert!(!Role::Viewer.has(Permission::ResourcesControl));
        assert!(!Role::Viewer.has(Permission::ProvidersWrite));
        assert!(!Role::Viewer.has(Permission::MembersManage));
        assert!(Role::Viewer.has(Permission::ResourcesRead));
        assert!(Role::Viewer.has(Permission::AgentsRead));
        assert!(!Role::Viewer.has(Permission::AgentsManage));
        assert!(!Role::Viewer.has(Permission::ConsoleAccess));
    }

    #[test]
    fn owner_cannot_be_managed_by_admin() {
        assert!(Role::Owner.can_assign(Role::Owner));
        assert!(Role::Admin.can_assign(Role::Admin));
        assert!(!Role::Admin.can_assign(Role::Owner));
        assert!(!Role::Admin.can_manage_member(Role::Owner));
        assert!(Role::Admin.can_manage_member(Role::Viewer));
        assert!(!Role::Operator.can_assign(Role::Viewer));
    }

    #[test]
    fn permission_rules_override_role_defaults() {
        let rules = vec![
            PermissionRule {
                permission: Permission::ResourcesControl,
                effect: RuleEffect::Allow,
            },
            PermissionRule {
                permission: Permission::MembersRead,
                effect: RuleEffect::Deny,
            },
        ];
        let permissions = effective_permissions(Role::Viewer, &rules);
        assert!(permissions.contains(&Permission::ResourcesControl));
        assert!(!permissions.contains(&Permission::MembersRead));
        assert_eq!(
            effective_permissions(Role::Owner, &rules).len(),
            Permission::ALL.len()
        );
    }

    #[test]
    fn permission_roundtrip() {
        for permission in Permission::ALL {
            assert_eq!(
                permission.as_str().parse::<Permission>().unwrap(),
                *permission
            );
        }
    }

    #[test]
    fn role_roundtrip() {
        for role in [Role::Owner, Role::Admin, Role::Operator, Role::Viewer] {
            assert_eq!(role.as_str().parse::<Role>().unwrap(), role);
        }
        assert!("bogus".parse::<Role>().is_err());
    }
}
