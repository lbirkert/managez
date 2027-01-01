use std::collections::HashMap;

use managez_core::{Permission, PermissionRule, Role, effective_permissions, next_id};
use managez_db::{membership, project};
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};

use crate::error::{ApiError, ApiResult};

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

pub async fn project_role_rules(
    db: &DatabaseConnection,
    project_id: i64,
) -> ApiResult<HashMap<String, Vec<PermissionRule>>> {
    let project = project::Entity::find_by_id(project_id)
        .one(db)
        .await?
        .ok_or(ApiError::NotFound)?;
    let Some(value) = project.role_rules else {
        return Ok(HashMap::new());
    };
    serde_json::from_value(value)
        .map_err(|_| ApiError::Internal(anyhow::anyhow!("invalid role rules in database")))
}

pub fn membership_role(membership: &membership::Model) -> ApiResult<Role> {
    membership
        .role
        .parse()
        .map_err(|_| ApiError::Internal(anyhow::anyhow!("invalid role stored in database")))
}

pub fn membership_rules(membership: &membership::Model) -> ApiResult<Vec<PermissionRule>> {
    let Some(value) = &membership.permission_rules else {
        return Ok(Vec::new());
    };
    serde_json::from_value(value.clone())
        .map_err(|_| ApiError::Internal(anyhow::anyhow!("invalid permission rules in database")))
}

pub async fn membership_permissions(
    db: &DatabaseConnection,
    membership: &membership::Model,
) -> ApiResult<Vec<Permission>> {
    let role = membership_role(membership)?;
    let role_rules = project_role_rules(db, membership.project_id).await?;
    let mut rules = role_rules.get(role.as_str()).cloned().unwrap_or_default();
    rules.extend(membership_rules(membership)?);
    Ok(effective_permissions(role, &rules))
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
