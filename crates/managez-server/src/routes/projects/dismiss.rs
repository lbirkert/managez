//! Per-user project dismissal endpoints.

use super::*;

#[derive(Debug, Deserialize)]
pub struct DismissProjectRequest {
    pub mode: String,
}

pub async fn dismiss_project(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(project_id): Path<i64>,
    Json(payload): Json<DismissProjectRequest>,
) -> ApiResult<Json<Value>> {
    if auth_session.user.is_guest {
        return Err(ApiError::ForbiddenDetail(
            "guest accounts cannot dismiss projects".to_owned(),
        ));
    }
    let member = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .filter(membership::Column::UserId.eq(auth_session.user.id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    if payload.mode != "once" && payload.mode != "always" {
        return Err(ApiError::Validation(
            "mode must be once or always".to_owned(),
        ));
    }
    let (fresh, roles) = crate::authz::load_membership_roles(&state.db, &member).await?;
    let role_ids = crate::authz::membership_role_ids(&fresh)?;
    if crate::authz::is_owner_assignment(&roles, &role_ids) {
        return Err(ApiError::Validation(
            "owned projects cannot be dismissed".to_owned(),
        ));
    }
    project_dismissal::Entity::delete_many()
        .filter(project_dismissal::Column::UserId.eq(auth_session.user.id))
        .filter(project_dismissal::Column::ProjectId.eq(project_id))
        .exec(&state.db)
        .await?;
    project_dismissal::ActiveModel {
        id: Set(next_id()),
        user_id: Set(auth_session.user.id),
        project_id: Set(member.project_id),
        mode: Set(payload.mode.clone()),
        session_id: Set((payload.mode == "once").then_some(auth_session.session.id)),
        created_at: Set(Utc::now().fixed_offset()),
    }
    .insert(&state.db)
    .await?;
    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "project.dismiss",
        Some(project_id.to_string()),
        json!({ "mode": payload.mode }),
    )
    .await;
    Ok(Json(json!({ "dismissed": payload.mode })))
}

pub async fn undismiss_project(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(project_id): Path<i64>,
) -> ApiResult<Json<Value>> {
    if auth_session.user.is_guest {
        return Err(ApiError::ForbiddenDetail(
            "guest accounts cannot manage dismissed projects".to_owned(),
        ));
    }
    membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .filter(membership::Column::UserId.eq(auth_session.user.id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    project_dismissal::Entity::delete_many()
        .filter(project_dismissal::Column::UserId.eq(auth_session.user.id))
        .filter(project_dismissal::Column::ProjectId.eq(project_id))
        .exec(&state.db)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn remove_member(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, user_id)): Path<(i64, i64)>,
) -> ApiResult<StatusCode> {
    let actor_membership = require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;
    let (_, roles) = crate::authz::load_membership_roles(&state.db, &actor_membership).await?;
    let actor_ids = crate::authz::membership_role_ids(&actor_membership)?;
    let actor_is_owner = crate::authz::is_owner_assignment(&roles, &actor_ids);

    let target = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .filter(membership::Column::UserId.eq(user_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    let target_ids = crate::authz::membership_role_ids(&target)?;
    let target_is_owner = crate::authz::is_owner_assignment(&roles, &target_ids);
    if target_is_owner && !actor_is_owner {
        return Err(ApiError::Forbidden);
    }
    if target_is_owner && super::members::owner_count(&state.db, project_id).await? <= 1 {
        return Err(ApiError::Validation(
            "a project must keep at least one owner".to_owned(),
        ));
    }

    membership::Entity::delete_by_id(target.id)
        .exec(&state.db)
        .await?;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "member.remove",
        Some(user_id.to_string()),
        json!({ "role_ids": target_ids }),
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}
