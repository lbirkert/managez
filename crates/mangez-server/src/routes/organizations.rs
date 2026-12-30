use axum::Json;
use axum::extract::{Path, State};
use mangez_core::Permission;
use mangez_db::{membership, organization, user};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth::AuthSession;
use crate::authz::require_permission;
use crate::error::ApiResult;
use crate::state::AppState;

#[derive(Debug, Serialize)]
struct OrganizationSummary {
    id: Uuid,
    name: String,
    slug: String,
    role: String,
}

pub async fn list_organizations(
    State(state): State<AppState>,
    auth_session: AuthSession,
) -> ApiResult<Json<Value>> {
    let memberships = membership::Entity::find()
        .filter(membership::Column::UserId.eq(auth_session.user.id))
        .all(&state.db)
        .await?;

    let mut organizations = Vec::new();
    for membership in memberships {
        if let Some(org) = organization::Entity::find_by_id(membership.organization_id)
            .one(&state.db)
            .await?
        {
            organizations.push(OrganizationSummary {
                id: org.id,
                name: org.name,
                slug: org.slug,
                role: membership.role,
            });
        }
    }

    Ok(Json(json!({ "organizations": organizations })))
}

#[derive(Debug, Serialize)]
struct MemberResponse {
    user_id: Uuid,
    email: String,
    display_name: String,
    role: String,
    created_at: chrono::DateTime<chrono::FixedOffset>,
}

pub async fn list_members(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(organization_id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        organization_id,
        auth_session.user.id,
        Permission::MembersRead,
    )
    .await?;

    let memberships = membership::Entity::find()
        .filter(membership::Column::OrganizationId.eq(organization_id))
        .all(&state.db)
        .await?;

    let mut members = Vec::new();
    for membership in memberships {
        if let Some(user) = user::Entity::find_by_id(membership.user_id)
            .one(&state.db)
            .await?
        {
            members.push(MemberResponse {
                user_id: user.id,
                email: user.email,
                display_name: user.display_name,
                role: membership.role,
                created_at: membership.created_at,
            });
        }
    }

    Ok(Json(json!({ "members": members })))
}
