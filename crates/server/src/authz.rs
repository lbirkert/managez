use mangez_core::{Permission, Role};
use mangez_db::membership;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};

/// Require the user to hold a permission in the given organization.
/// Returns the membership row on success; hides org existence when the user
/// is not a member by answering 404.
pub async fn require_permission(
    db: &DatabaseConnection,
    organization_id: Uuid,
    user_id: Uuid,
    permission: Permission,
) -> ApiResult<membership::Model> {
    let membership = membership::Entity::find()
        .filter(membership::Column::OrganizationId.eq(organization_id))
        .filter(membership::Column::UserId.eq(user_id))
        .one(db)
        .await?
        .ok_or(ApiError::NotFound)?;

    let role: Role = membership
        .role
        .parse()
        .map_err(|_| ApiError::Internal(anyhow::anyhow!("invalid role stored in database")))?;

    if !role.has(permission) {
        return Err(ApiError::Forbidden);
    }

    Ok(membership)
}

/// Record an audit event. Failures are logged, not surfaced to callers, so an
/// audit hiccup does not break the primary operation.
pub async fn audit(
    db: &impl sea_orm::ConnectionTrait,
    organization_id: Option<Uuid>,
    actor_user_id: Option<Uuid>,
    action: &str,
    target: Option<String>,
    metadata: serde_json::Value,
) {
    use sea_orm::ActiveModelTrait;
    use sea_orm::Set;
    let now = chrono::Utc::now().fixed_offset();
    let event = mangez_db::audit_event::ActiveModel {
        id: Set(Uuid::new_v4()),
        organization_id: Set(organization_id),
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
