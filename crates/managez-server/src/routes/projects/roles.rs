//! Project role permission rule endpoints.

use super::*;

#[derive(Debug, Serialize)]
pub(super) struct RoleResponse {
    role: String,
    permissions: Vec<String>,
    rules: Vec<PermissionRule>,
}

pub(super) fn role_response(
    role: Role,
    project_role_rules: &HashMap<String, Vec<PermissionRule>>,
) -> RoleResponse {
    let rules = if role == Role::Owner {
        Vec::new()
    } else {
        project_role_rules
            .get(role.as_str())
            .cloned()
            .unwrap_or_default()
    };
    let permissions = effective_permissions(role, &rules)
        .into_iter()
        .map(|permission| permission.as_str().to_owned())
        .collect();
    RoleResponse {
        role: role.as_str().to_owned(),
        permissions,
        rules,
    }
}

pub async fn list_roles(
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
    let role_rules = project_role_rules(&state.db, project_id).await?;
    let roles: Vec<RoleResponse> = [Role::Owner, Role::Admin, Role::Operator, Role::Viewer]
        .into_iter()
        .map(|role| role_response(role, &role_rules))
        .collect();
    Ok(Json(json!({ "roles": roles })))
}

#[derive(Debug, Deserialize)]
pub struct UpdateRolePermissionsRequest {
    #[serde(default)]
    pub rules: Vec<PermissionRule>,
}

pub async fn update_role_permissions(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, role_name)): Path<(i64, String)>,
    Json(payload): Json<UpdateRolePermissionsRequest>,
) -> ApiResult<Json<Value>> {
    let actor_membership = require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;
    let actor_role = membership_role(&actor_membership)?;
    let role = parse_role(&role_name)?;
    if role == Role::Owner {
        return Err(ApiError::Validation(
            "project owners always have full access".to_owned(),
        ));
    }
    if !actor_role.can_assign(role) || !actor_role.can_manage_member(role) {
        return Err(ApiError::Forbidden);
    }
    permission_strings(&payload.rules)?;
    let project = project::Entity::find_by_id(project_id)
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    let mut rules_map: HashMap<String, Vec<PermissionRule>> = match &project.role_rules {
        Some(value) => serde_json::from_value(value.clone())
            .map_err(|_| ApiError::Internal(anyhow::anyhow!("invalid role rules in database")))?,
        None => HashMap::new(),
    };
    if payload.rules.is_empty() {
        rules_map.remove(role.as_str());
    } else {
        rules_map.insert(role.as_str().to_owned(), payload.rules.clone());
    }
    let stored = if rules_map.is_empty() {
        None
    } else {
        Some(
            serde_json::to_value(&rules_map)
                .map_err(|e| ApiError::Internal(anyhow::anyhow!("encode role rules: {e}")))?,
        )
    };
    let mut active: project::ActiveModel = project.into();
    active.role_rules = Set(stored);
    active.updated_at = Set(Utc::now().fixed_offset());
    active.update(&state.db).await?;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "role.permissions_update",
        Some(role.as_str().to_owned()),
        json!({ "rules": payload.rules }),
    )
    .await;

    Ok(Json(json!({
        "role": role_response(role, &rules_map),
    })))
}

pub(super) async fn owner_count(
    db: &impl sea_orm::ConnectionTrait,
    project_id: i64,
) -> ApiResult<u64> {
    let owners = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .filter(membership::Column::Role.eq(Role::Owner.as_str()))
        .all(db)
        .await?;
    Ok(owners.len() as u64)
}

#[derive(Debug, Deserialize)]
pub struct UpdateMemberRequest {
    pub role: String,
}

pub async fn update_member(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, user_id)): Path<(i64, i64)>,
    Json(payload): Json<UpdateMemberRequest>,
) -> ApiResult<Json<Value>> {
    let actor_membership = require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;
    let actor_role = membership_role(&actor_membership)?;
    let new_role = parse_role(&payload.role)?;

    let target = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .filter(membership::Column::UserId.eq(user_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    if is_guest_user(&state, user_id).await? {
        return Err(ApiError::Validation(
            "guest membership must be managed through guest access".to_owned(),
        ));
    }
    let target_role = membership_role(&target)?;

    if !actor_role.can_manage_member(target_role) || !actor_role.can_assign(new_role) {
        return Err(ApiError::Forbidden);
    }

    if target_role == Role::Owner
        && new_role != Role::Owner
        && owner_count(&state.db, project_id).await? <= 1
    {
        return Err(ApiError::Validation(
            "a project must keep at least one owner".to_owned(),
        ));
    }

    let mut active: membership::ActiveModel = target.into();
    active.role = Set(new_role.as_str().to_owned());
    active.update(&state.db).await?;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "member.update",
        Some(user_id.to_string()),
        json!({ "role": new_role.as_str() }),
    )
    .await;

    Ok(Json(json!({
        "member": {
            "user_id": user_id.to_string(),
            "role": new_role.as_str(),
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
    let actor_membership = require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;
    let actor_role = membership_role(&actor_membership)?;
    let target = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .filter(membership::Column::UserId.eq(user_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    if is_guest_user(&state, user_id).await? {
        return Err(ApiError::Validation(
            "guest membership must be managed through guest access".to_owned(),
        ));
    }
    if !actor_role.can_manage_member(membership_role(&target)?) {
        return Err(ApiError::Forbidden);
    }
    permission_strings(&payload.rules)?;
    let rules = payload.rules;
    let mut active: membership::ActiveModel = target.into();
    active.permission_rules = Set(if rules.is_empty() {
        None
    } else {
        Some(
            serde_json::to_value(&rules)
                .map_err(|e| ApiError::Internal(anyhow::anyhow!("encode permission rules: {e}")))?,
        )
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
