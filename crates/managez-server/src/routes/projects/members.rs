//! Project members, role assignment and per-member permission endpoints.

use super::*;

#[derive(Debug, Serialize)]
pub(super) struct MemberResponse {
    #[serde(with = "managez_core::id::as_string")]
    user_id: i64,
    email: String,
    display_name: String,
    avatar_url: String,
    role: String,
    role_ids: Vec<String>,
    is_guest: bool,
    permission_rules: Vec<PermissionRule>,
    permissions: Vec<String>,
    created_at: chrono::DateTime<chrono::FixedOffset>,
}

pub(super) async fn owner_count(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
) -> ApiResult<u64> {
    let roles = crate::authz::ensure_project_roles(db, project_id).await?;
    let memberships = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .all(db)
        .await?;
    let mut count = 0u64;
    for member in memberships {
        let ids = crate::authz::membership_role_ids(&member)?;
        if crate::authz::is_owner_assignment(&roles, &ids) {
            count += 1;
        }
    }
    Ok(count)
}

pub async fn list_members(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(project_id): Path<i64>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersRead,
    )
    .await?;

    let memberships = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .all(&state.db)
        .await?;

    let mut members = Vec::new();
    for membership in memberships {
        if let Some(user) = user::Entity::find_by_id(membership.user_id)
            .one(&state.db)
            .await?
        {
            let (fresh, roles) =
                crate::authz::load_membership_roles(&state.db, &membership).await?;
            let role_ids = crate::authz::membership_role_ids(&fresh)?;
            let role = crate::authz::top_role(&roles, &role_ids)
                .map(|r| r.name.clone())
                .unwrap_or_else(|| MEMBER_ROLE_NAME.to_owned());
            members.push(MemberResponse {
                user_id: user.id,
                email: user.email.clone(),
                display_name: user.display_name,
                avatar_url: versioned_avatar_url(&state.db, "user", user.id).await?,
                role,
                role_ids,
                is_guest: user.is_guest,
                permission_rules: membership_rules(&fresh)?,
                permissions: permission_names(&state.db, &fresh).await?,
                created_at: membership.created_at,
            });
        }
    }

    Ok(Json(json!({ "members": members })))
}

#[derive(Debug, Deserialize)]
pub struct UpdateMemberRolesRequest {
    #[serde(default)]
    pub role_ids: Vec<String>,
}

pub async fn update_member_roles(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, user_id)): Path<(i64, i64)>,
    Json(payload): Json<UpdateMemberRolesRequest>,
) -> ApiResult<Json<Value>> {
    let actor_membership = require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;
    let (_, roles) = crate::authz::load_membership_roles(&state.db, &actor_membership).await?;
    let actor_role_ids = crate::authz::membership_role_ids(&actor_membership)?;
    let actor_is_owner = crate::authz::is_owner_assignment(&roles, &actor_role_ids);

    let target = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .filter(membership::Column::UserId.eq(user_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    let target_role_ids = crate::authz::membership_role_ids(&target)?;
    let target_was_owner = crate::authz::is_owner_assignment(&roles, &target_role_ids);

    let owner_role = roles
        .iter()
        .find(|r| r.name == OWNER_ROLE_NAME)
        .cloned()
        .ok_or(ApiError::Internal(anyhow::anyhow!(
            "owner role missing from project"
        )))?;
    let member_role = crate::authz::member_role(&roles)?.clone();

    let mut new_ids: Vec<String> = Vec::new();
    for id in &payload.role_ids {
        let id = id.trim().to_owned();
        if id.is_empty() {
            continue;
        }
        let parsed = id
            .parse::<i64>()
            .map_err(|_| ApiError::Validation("invalid role id".to_owned()))?;
        let role = roles
            .iter()
            .find(|r| r.id == parsed)
            .ok_or_else(|| ApiError::Validation("role does not belong to project".to_owned()))?;
        if role.id == member_role.id {
            continue;
        }
        if role.id == owner_role.id && !actor_is_owner {
            return Err(ApiError::Forbidden);
        }
        if !new_ids.contains(&role.id.to_string()) {
            new_ids.push(role.id.to_string());
        }
    }

    let new_is_owner = new_ids.iter().any(|id| id == &owner_role.id.to_string());
    if target_was_owner && !new_is_owner {
        let still_has_owner = membership::Entity::find()
            .filter(membership::Column::ProjectId.eq(project_id))
            .all(&state.db)
            .await?
            .into_iter()
            .filter(|m| m.id != target.id)
            .any(|m| {
                crate::authz::membership_role_ids(&m)
                    .map(|ids| crate::authz::is_owner_assignment(&roles, &ids))
                    .unwrap_or(false)
            });
        if !still_has_owner {
            return Err(ApiError::Validation(
                "a project must keep at least one owner".to_owned(),
            ));
        }
    }

    let top_name = crate::authz::top_role(&roles, &new_ids)
        .map(|r| r.name.clone())
        .unwrap_or_else(|| MEMBER_ROLE_NAME.to_owned());
    let mut active: membership::ActiveModel = target.into();
    active.roles = Set(Some(serde_json::json!(new_ids)));
    active.role = Set(top_name.clone());
    let updated = active.update(&state.db).await?;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "member.roles_update",
        Some(user_id.to_string()),
        json!({ "role_ids": new_ids, "role": top_name }),
    )
    .await;

    Ok(Json(json!({
        "member": {
            "user_id": user_id.to_string(),
            "role": top_name,
            "role_ids": new_ids,
            "permission_rules": membership_rules(&updated)?,
            "permissions": permission_names(&state.db, &updated).await?,
        }
    })))
}

#[derive(Debug, Deserialize)]
pub struct UpdateMemberPermissionsRequest {
    #[serde(default)]
    pub rules: Vec<PermissionRule>,
}

pub async fn update_member_permissions(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, user_id)): Path<(i64, i64)>,
    Json(payload): Json<UpdateMemberPermissionsRequest>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;
    let target = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .filter(membership::Column::UserId.eq(user_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    let (fresh, roles) = crate::authz::load_membership_roles(&state.db, &target).await?;
    let role_ids = crate::authz::membership_role_ids(&fresh)?;
    if crate::authz::is_owner_assignment(&roles, &role_ids) {
        return Err(ApiError::Validation(
            "project owners always have full access".to_owned(),
        ));
    }
    let rules = super::roles::normalize_rules(&payload.rules);
    let mut active: membership::ActiveModel = fresh.clone().into();
    active.permission_rules = Set(if rules.is_empty() {
        None
    } else {
        Some(rules_to_value(&rules))
    });
    let updated = active.update(&state.db).await?;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "member.permissions_update",
        Some(user_id.to_string()),
        json!({ "rules": rules }),
    )
    .await;

    Ok(Json(json!({
        "member": {
            "user_id": user_id.to_string(),
            "permission_rules": rules,
            "permissions": permission_names(&state.db, &updated).await?,
        }
    })))
}
