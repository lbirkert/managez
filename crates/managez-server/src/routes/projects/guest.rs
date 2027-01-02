//! Project guest membership configuration endpoints.

use super::*;

#[derive(Debug, Deserialize)]
pub struct GuestAccessRequest {
    #[serde(default)]
    pub rules: Vec<PermissionRule>,
}

/// Enable (or update) the shared guest membership for this project.
pub async fn enable_guest_access(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(project_id): Path<i64>,
    Json(payload): Json<GuestAccessRequest>,
) -> ApiResult<Json<Value>> {
    let actor_membership = require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;
    let actor_role = membership_role(&actor_membership)?;
    if !actor_role.can_assign(Role::Viewer) {
        return Err(ApiError::Forbidden);
    }
    permission_strings(&payload.rules)?;
    let guest = crate::routes::auth::ensure_guest_user(&state).await?;
    let rules_json = if payload.rules.is_empty() {
        None
    } else {
        Some(
            serde_json::to_value(&payload.rules)
                .map_err(|e| ApiError::Internal(anyhow::anyhow!("encode permission rules: {e}")))?,
        )
    };
    let existing = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .filter(membership::Column::UserId.eq(guest.id))
        .one(&state.db)
        .await?;
    let now = Utc::now().fixed_offset();
    let membership = if let Some(existing) = existing {
        let mut active: membership::ActiveModel = existing.into();
        active.role = Set(Role::Viewer.as_str().to_owned());
        active.permission_rules = Set(rules_json);
        active.update(&state.db).await?
    } else {
        membership::ActiveModel {
            id: Set(next_id()),
            project_id: Set(project_id),
            user_id: Set(guest.id),
            role: Set(Role::Viewer.as_str().to_owned()),
            permission_rules: Set(rules_json),
            created_at: Set(now),
        }
        .insert(&state.db)
        .await?
    };

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "guest_access.update",
        Some(guest.id.to_string()),
        json!({ "rules": payload.rules }),
    )
    .await;

    Ok(Json(json!({
        "enabled": true,
        "member": {
            "user_id": guest.id.to_string(),
            "role": membership.role,
            "permission_rules": payload.rules,
            "permissions": permission_names(&state.db, &membership).await?,
        }
    })))
}

pub async fn disable_guest_access(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(project_id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let actor_membership = require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;
    if !membership_role(&actor_membership)?.can_manage_member(Role::Viewer) {
        return Err(ApiError::Forbidden);
    }
    let guest = user::Entity::find()
        .filter(user::Column::Email.eq(crate::routes::auth::GUEST_EMAIL))
        .one(&state.db)
        .await?;
    if let Some(guest) = guest {
        membership::Entity::delete_many()
            .filter(membership::Column::ProjectId.eq(project_id))
            .filter(membership::Column::UserId.eq(guest.id))
            .exec(&state.db)
            .await?;
    }
    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "guest_access.disable",
        None,
        json!({}),
    )
    .await;
    Ok(Json(json!({ "enabled": false })))
}
