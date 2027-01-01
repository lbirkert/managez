use axum::Json;
use axum::extract::{Path, State};
use managez_core::Permission;
use managez_db::audit_event;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};

use crate::auth::AuthSession;
use crate::authz::require_permission;
use crate::error::ApiResult;
use crate::state::AppState;

pub async fn list_audit_events(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(project_id): Path<i64>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::AuditRead,
    )
    .await?;

    let events = audit_event::Entity::find()
        .filter(audit_event::Column::ProjectId.eq(project_id))
        .order_by_desc(audit_event::Column::CreatedAt)
        .all(&state.db)
        .await?;

    let events: Vec<Value> = events
        .into_iter()
        .map(|event| {
            json!({
                "id": event.id.to_string(),
                "project_id": event.project_id.map(|id| id.to_string()),
                "actor_user_id": event.actor_user_id.map(|id| id.to_string()),
                "action": event.action,
                "target": event.target,
                "metadata": event.metadata,
                "created_at": event.created_at,
            })
        })
        .collect();

    Ok(Json(json!({ "events": events })))
}
