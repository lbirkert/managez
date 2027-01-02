use std::collections::HashSet;

use managez_core::{Permission, PermissionRule, RuleEffect, next_id, resolve_permissions};
use managez_db::{membership, project_role, user};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    QueryOrder, Set,
};

use crate::error::{ApiError, ApiResult};
use crate::settings::load_settings;

pub const OWNER_ROLE_NAME: &str = "owner";
pub const MEMBER_ROLE_NAME: &str = "member";

pub fn default_member_rules() -> Vec<PermissionRule> {
    [
        Permission::MembersRead,
        Permission::ProvidersRead,
        Permission::AgentsRead,
        Permission::AgentsDetailsRead,
        Permission::AgentsMetricsRead,
        Permission::ResourcesRead,
        Permission::ResourcesLogsRead,
        Permission::FilesRead,
    ]
    .into_iter()
    .map(|permission| PermissionRule {
        permission,
        effect: RuleEffect::Allow,
    })
    .collect()
}

pub fn role_rules(role: &project_role::Model) -> ApiResult<Vec<PermissionRule>> {
    let Some(value) = &role.permissions else {
        return Ok(Vec::new());
    };
    serde_json::from_value(value.clone())
        .map_err(|_| ApiError::Internal(anyhow::anyhow!("invalid role permissions in database")))
}

pub fn membership_rules(membership: &membership::Model) -> ApiResult<Vec<PermissionRule>> {
    let Some(value) = &membership.permission_rules else {
        return Ok(Vec::new());
    };
    serde_json::from_value(value.clone())
        .map_err(|_| ApiError::Internal(anyhow::anyhow!("invalid permission rules in database")))
}

pub fn role_ids_from_value(value: &Option<serde_json::Value>) -> ApiResult<Vec<String>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    serde_json::from_value(value.clone())
        .map_err(|_| ApiError::Internal(anyhow::anyhow!("invalid role ids in database")))
}

pub fn membership_role_ids(membership: &membership::Model) -> ApiResult<Vec<String>> {
    role_ids_from_value(&membership.roles)
}

pub fn rules_to_value(rules: &[PermissionRule]) -> serde_json::Value {
    serde_json::to_value(rules).unwrap_or_else(|_| serde_json::json!([]))
}

/// Create the fixed `@owner` and `@member` roles for a project if they are
/// missing, normalize their positions, and backfill legacy membership rows.
pub async fn ensure_project_roles(
    db: &DatabaseConnection,
    project_id: i64,
) -> ApiResult<Vec<project_role::Model>> {
    let mut roles = project_role::Entity::find()
        .filter(project_role::Column::ProjectId.eq(project_id))
        .order_by_asc(project_role::Column::Position)
        .order_by_asc(project_role::Column::Id)
        .all(db)
        .await?;

    let now = chrono::Utc::now().fixed_offset();
    let mut changed = false;

    let owner_pos = roles.iter().position(|r| r.name == OWNER_ROLE_NAME);
    let owner_id = if let Some(idx) = owner_pos {
        let role = &roles[idx];
        if role.position != 0 {
            let mut active: project_role::ActiveModel = role.clone().into();
            active.position = Set(0);
            active.updated_at = Set(now);
            active.update(db).await?;
            changed = true;
        }
        role.id
    } else {
        let id = next_id();
        let created = project_role::ActiveModel {
            id: Set(id),
            project_id: Set(project_id),
            name: Set(OWNER_ROLE_NAME.to_owned()),
            position: Set(0),
            permissions: Set(Some(serde_json::json!([]))),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(db)
        .await?;
        changed = true;
        created.id
    };

    let member_pos = roles.iter().position(|r| r.name == MEMBER_ROLE_NAME);
    let member_id = if let Some(idx) = member_pos {
        roles[idx].id
    } else {
        let id = next_id();
        let created = project_role::ActiveModel {
            id: Set(id),
            project_id: Set(project_id),
            name: Set(MEMBER_ROLE_NAME.to_owned()),
            position: Set(0),
            permissions: Set(Some(rules_to_value(&default_member_rules()))),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(db)
        .await?;
        changed = true;
        created.id
    };

    if changed {
        roles = project_role::Entity::find()
            .filter(project_role::Column::ProjectId.eq(project_id))
            .order_by_asc(project_role::Column::Position)
            .order_by_asc(project_role::Column::Id)
            .all(db)
            .await?;
        normalize_role_positions(db, project_id, &roles).await?;
        roles = project_role::Entity::find()
            .filter(project_role::Column::ProjectId.eq(project_id))
            .order_by_asc(project_role::Column::Position)
            .order_by_asc(project_role::Column::Id)
            .all(db)
            .await?;
    }

    // Backfill legacy single-role memberships.
    let memberships = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .all(db)
        .await?;
    for row in memberships {
        if row.roles.is_some() {
            continue;
        }
        let assigned = if row.role == OWNER_ROLE_NAME {
            vec![owner_id.to_string()]
        } else {
            Vec::new()
        };
        let mut active: membership::ActiveModel = row.into();
        active.roles = Set(Some(serde_json::json!(assigned)));
        active.role = Set(if assigned.is_empty() {
            MEMBER_ROLE_NAME.to_owned()
        } else {
            OWNER_ROLE_NAME.to_owned()
        });
        active.update(db).await?;
    }

    let _ = member_id;
    Ok(roles)
}

/// Keep `@owner` at position 0, `@member` last, and custom roles ordered in
/// between without changing their relative order.
pub async fn normalize_role_positions(
    db: &impl ConnectionTrait,
    project_id: i64,
    roles: &[project_role::Model],
) -> ApiResult<()> {
    let mut ordered: Vec<&project_role::Model> = roles.iter().collect();
    ordered.sort_by_key(|role| {
        if role.name == OWNER_ROLE_NAME {
            (0, role.position, role.id)
        } else if role.name == MEMBER_ROLE_NAME {
            (2, role.position, role.id)
        } else {
            (1, role.position, role.id)
        }
    });
    let now = chrono::Utc::now().fixed_offset();
    for (index, role) in ordered.iter().enumerate() {
        let pos = index as i32;
        if role.position != pos {
            let mut active: project_role::ActiveModel = (*role).clone().into();
            active.position = Set(pos);
            active.updated_at = Set(now);
            active.update(db).await?;
        }
    }
    let _ = project_id;
    Ok(())
}

pub fn owner_role_id(roles: &[project_role::Model]) -> Option<i64> {
    roles
        .iter()
        .find(|role| role.name == OWNER_ROLE_NAME)
        .map(|role| role.id)
}

pub fn member_role(roles: &[project_role::Model]) -> ApiResult<&project_role::Model> {
    roles
        .iter()
        .find(|role| role.name == MEMBER_ROLE_NAME)
        .ok_or_else(|| ApiError::Internal(anyhow::anyhow!("missing @member role")))
}

pub fn is_owner_assignment(roles: &[project_role::Model], role_ids: &[String]) -> bool {
    let Some(owner_id) = owner_role_id(roles) else {
        return false;
    };
    let owner = owner_id.to_string();
    role_ids.iter().any(|id| id == &owner)
}

pub fn top_role<'a>(
    roles: &'a [project_role::Model],
    role_ids: &[String],
) -> Option<&'a project_role::Model> {
    let mut assigned: Vec<&project_role::Model> = roles
        .iter()
        .filter(|role| role_ids.iter().any(|id| id == &role.id.to_string()))
        .collect();
    assigned.sort_by_key(|role| role.position);
    assigned.first().copied()
}

pub fn assigned_roles<'a>(
    roles: &'a [project_role::Model],
    role_ids: &[String],
) -> Vec<&'a project_role::Model> {
    let mut assigned: Vec<&project_role::Model> = roles
        .iter()
        .filter(|role| {
            role.name != MEMBER_ROLE_NAME && role_ids.iter().any(|id| id == &role.id.to_string())
        })
        .collect();
    assigned.sort_by_key(|role| role.position);
    assigned
}

/// Resolve permissions for a set of explicit role ids plus per-member overrides.
pub fn resolve_for_roles(
    roles: &[project_role::Model],
    role_ids: &[String],
    user_rules: &[PermissionRule],
) -> ApiResult<Vec<Permission>> {
    if is_owner_assignment(roles, role_ids) {
        return Ok(Permission::ALL.to_vec());
    }
    let member = member_role(roles)?;
    let member_rules = role_rules(member)?;

    let mut assigned = assigned_roles(roles, role_ids);
    // Apply from lowest precedence (largest position) to highest.
    assigned.sort_by(|a, b| b.position.cmp(&a.position));

    let mut layers: Vec<Vec<PermissionRule>> = vec![member_rules];
    for role in assigned {
        layers.push(role_rules(role)?);
    }
    layers.push(user_rules.to_vec());

    let refs: Vec<&[PermissionRule]> = layers.iter().map(Vec::as_slice).collect();
    Ok(resolve_permissions(&refs))
}

/// Effective permissions of a role by itself (used for displaying roles).
pub fn resolve_role_permissions(
    roles: &[project_role::Model],
    role: &project_role::Model,
) -> ApiResult<Vec<Permission>> {
    if role.name == OWNER_ROLE_NAME {
        return Ok(Permission::ALL.to_vec());
    }
    let member = member_role(roles)?;
    let mut layers: Vec<Vec<PermissionRule>> = vec![role_rules(member)?];
    if role.id != member.id {
        layers.push(role_rules(role)?);
    }
    let refs: Vec<&[PermissionRule]> = layers.iter().map(Vec::as_slice).collect();
    Ok(resolve_permissions(&refs))
}

pub async fn cap_guest_permissions(
    db: &impl ConnectionTrait,
    permissions: Vec<Permission>,
) -> ApiResult<Vec<Permission>> {
    let settings = load_settings(db).await?;
    let allowed: HashSet<Permission> = settings.guest_permissions.into_iter().collect();
    Ok(permissions
        .into_iter()
        .filter(|permission| allowed.contains(permission))
        .collect())
}

pub async fn load_membership_roles(
    db: &DatabaseConnection,
    membership: &membership::Model,
) -> ApiResult<(membership::Model, Vec<project_role::Model>)> {
    let roles = ensure_project_roles(db, membership.project_id).await?;
    let fresh = membership::Entity::find_by_id(membership.id)
        .one(db)
        .await?
        .unwrap_or_else(|| membership.clone());
    Ok((fresh, roles))
}

pub async fn membership_permissions(
    db: &DatabaseConnection,
    membership: &membership::Model,
) -> ApiResult<Vec<Permission>> {
    let (fresh, roles) = load_membership_roles(db, membership).await?;
    let role_ids = membership_role_ids(&fresh)?;
    let user_rules = membership_rules(&fresh)?;
    let mut permissions = resolve_for_roles(&roles, &role_ids, &user_rules)?;
    let member_user = user::Entity::find_by_id(fresh.user_id).one(db).await?;
    if member_user.map(|user| user.is_guest).unwrap_or(false) {
        permissions = cap_guest_permissions(db, permissions).await?;
    }
    Ok(permissions)
}

/// Require the user to hold a permission in the given project.
/// Returns the membership row on success; hides project existence when the user
/// is not a member by answering 404.
pub async fn require_permission(
    db: &DatabaseConnection,
    project_id: i64,
    user_id: i64,
    permission: Permission,
) -> ApiResult<membership::Model> {
    let membership = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .filter(membership::Column::UserId.eq(user_id))
        .one(db)
        .await?
        .ok_or(ApiError::NotFound)?;

    if !membership_permissions(db, &membership)
        .await?
        .contains(&permission)
    {
        return Err(ApiError::Forbidden);
    }

    Ok(membership)
}

/// Record an audit event. Failures are logged, not surfaced to callers, so an
/// audit hiccup does not break the primary operation.
pub async fn audit(
    db: &impl sea_orm::ConnectionTrait,
    project_id: Option<i64>,
    actor_user_id: Option<i64>,
    action: &str,
    target: Option<String>,
    metadata: serde_json::Value,
) {
    use sea_orm::ActiveModelTrait;
    use sea_orm::Set;
    let now = chrono::Utc::now().fixed_offset();
    let event = managez_db::audit_event::ActiveModel {
        id: Set(next_id()),
        project_id: Set(project_id),
        actor_user_id: Set(actor_user_id),
        action: Set(action.to_owned()),
        target: Set(target),
        metadata: Set(metadata),
        created_at: Set(now),
    };
    if let Err(err) = event.insert(db).await {
        tracing::warn!(error = %err, action, "failed to write audit event");
    }
}
