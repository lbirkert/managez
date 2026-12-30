use axum::Json;
use axum::extract::{Path, State};
use mangez_core::Permission;
use mangez_db::audit_event;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth::AuthSession;
use crate::authz::require_permission;
use crate::error::ApiResult;
use crate::state::AppState;

pub async fn list_audit_events(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(organization_id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        organization_id,
        auth_session.user.id,
        Permission::AuditRead,
    )
    .await?;

    let events = audit_event::Entity::find()
        .filter(audit_event::Column::OrganizationId.eq(organization_id))
        .order_by_desc(audit_event::Column::CreatedAt)
        .all(&state.db)
        .await?;

    Ok(Json(json!({ "events": events })))
}
