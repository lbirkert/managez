use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::CoreError;

/// Fine-grained permissions. Roles store explicit allow/deny rules for these;
/// any permission without a rule inherits from lower-precedence roles.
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

    fn index(self) -> usize {
        Permission::ALL
            .iter()
            .position(|candidate| *candidate == self)
            .expect("all permissions are listed")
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

/// An explicit allow or deny rule for a permission. A missing rule means
/// "none" and inherits from lower-precedence layers.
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

/// Resolve effective permissions from ordered rule layers.
///
/// Layers are ordered from lowest to highest precedence. Later layers override
/// earlier ones for the same permission; permissions without an explicit
/// allow resolve to denied.
pub fn resolve_permissions(layers: &[&[PermissionRule]]) -> Vec<Permission> {
    let mut state: Vec<Option<RuleEffect>> = vec![None; Permission::ALL.len()];
    for layer in layers {
        for rule in *layer {
            state[rule.permission.index()] = Some(rule.effect);
        }
    }
    Permission::ALL
        .iter()
        .enumerate()
        .filter_map(|(i, permission)| (state[i] == Some(RuleEffect::Allow)).then_some(*permission))
        .collect()
}

/// Convenience wrapper for a single layer of rules over an empty baseline.
pub fn effective_permissions(rules: &[PermissionRule]) -> Vec<Permission> {
    resolve_permissions(&[rules])
}

impl fmt::Display for RuleEffect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RuleEffect::Allow => f.write_str("allow"),
            RuleEffect::Deny => f.write_str("deny"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn higher_precedence_rules_override_lower_layers() {
        let base = vec![
            PermissionRule {
                permission: Permission::ResourcesControl,
                effect: RuleEffect::Deny,
            },
            PermissionRule {
                permission: Permission::MembersRead,
                effect: RuleEffect::Allow,
            },
        ];
        let admin = vec![
            PermissionRule {
                permission: Permission::ResourcesControl,
                effect: RuleEffect::Allow,
            },
            PermissionRule {
                permission: Permission::MembersRead,
                effect: RuleEffect::Deny,
            },
        ];
        let effective = resolve_permissions(&[&base, &admin]);
        assert!(effective.contains(&Permission::ResourcesControl));
        assert!(!effective.contains(&Permission::MembersRead));
    }

    #[test]
    fn none_inherits_from_lower_layer() {
        let base = vec![PermissionRule {
            permission: Permission::AgentsRead,
            effect: RuleEffect::Allow,
        }];
        let custom = vec![PermissionRule {
            permission: Permission::FilesRead,
            effect: RuleEffect::Allow,
        }];
        let effective = resolve_permissions(&[&base, &custom]);
        assert!(effective.contains(&Permission::AgentsRead));
        assert!(effective.contains(&Permission::FilesRead));
        assert!(!effective.contains(&Permission::FilesWrite));
    }

    #[test]
    fn empty_layers_grant_nothing() {
        assert!(resolve_permissions(&[&[]]).is_empty());
    }
}
