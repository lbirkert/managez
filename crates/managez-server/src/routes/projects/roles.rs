//! Project role management endpoints.

use super::*;

#[derive(Debug, Serialize)]
pub(super) struct RoleResponse {
    id: String,
    name: String,
    position: i32,
    permissions: Vec<String>,
    rules: Vec<PermissionRule>,
    owner: bool,
    member: bool,
}

pub(super) fn role_response(
    roles: &[project_role::Model],
    role: &project_role::Model,
) -> ApiResult<RoleResponse> {
    let permissions = crate::authz::resolve_role_permissions(roles, role)?
        .into_iter()
        .map(|permission| permission.as_str().to_owned())
        .collect();
    let rules = if role.name == OWNER_ROLE_NAME {
        Vec::new()
    } else {
        crate::authz::role_rules(role)?
    };
    Ok(RoleResponse {
        id: role.id.to_string(),
        name: role.name.clone(),
        position: role.position,
        permissions,
        rules,
        owner: role.name == OWNER_ROLE_NAME,
        member: role.name == MEMBER_ROLE_NAME,
    })
}

async fn role_responses(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
) -> ApiResult<Vec<RoleResponse>> {
    let roles = crate::authz::ensure_project_roles(db, project_id).await?;
    roles
        .iter()
        .map(|role| role_response(&roles, role))
        .collect()
}

fn normalize_role_name(input: &str) -> ApiResult<String> {
    let name = input.trim().trim_start_matches('@').trim().to_lowercase();
    if name.is_empty() || name.len() > 32 {
        return Err(ApiError::Validation(
            "role name must be between 1 and 32 characters".to_owned(),
        ));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(ApiError::Validation(
            "role name may only contain letters, numbers, hyphens and underscores".to_owned(),
        ));
    }
    if name == OWNER_ROLE_NAME || name == MEMBER_ROLE_NAME {
        return Err(ApiError::Validation(
            "owner and member are reserved role names".to_owned(),
        ));
    }
    Ok(name)
}

pub(super) fn normalize_rules(rules: &[PermissionRule]) -> Vec<PermissionRule> {
    let mut result: Vec<PermissionRule> = Vec::new();
    for rule in rules {
        if let Some(existing) = result
            .iter_mut()
            .find(|existing| existing.permission == rule.permission)
        {
            existing.effect = rule.effect;
        } else {
            result.push(rule.clone());
        }
    }
    result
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
    let roles = role_responses(&state.db, project_id).await?;
    Ok(Json(json!({ "roles": roles })))
}

#[derive(Debug, Deserialize)]
pub struct CreateRoleRequest {
    pub name: String,
}

pub async fn create_role(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(project_id): Path<i64>,
    Json(payload): Json<CreateRoleRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;
    let name = normalize_role_name(&payload.name)?;
    let roles = crate::authz::ensure_project_roles(&state.db, project_id).await?;
    if roles.iter().any(|role| role.name == name) {
        return Err(ApiError::Conflict(
            "a role with that name already exists".to_owned(),
        ));
    }
    let member = crate::authz::member_role(&roles)?;
    let position = member.position;
    let now = Utc::now().fixed_offset();
    let role = project_role::ActiveModel {
        id: Set(next_id()),
        project_id: Set(project_id),
        name: Set(name.clone()),
        position: Set(position),
        permissions: Set(Some(rules_to_value(&[]))),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await?;
    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "role.create",
        Some(role.id.to_string()),
        json!({ "name": name }),
    )
    .await;

    let roles = crate::authz::ensure_project_roles(&state.db, project_id).await?;
    crate::authz::normalize_role_positions(&state.db, project_id, &roles).await?;
    let roles = crate::authz::ensure_project_roles(&state.db, project_id).await?;
    let created = roles
        .iter()
        .find(|r| r.id == role.id)
        .map(|r| role_response(&roles, r))
        .transpose()?
        .ok_or(ApiError::NotFound)?;
    Ok((StatusCode::CREATED, Json(json!({ "role": created }))))
}

#[derive(Debug, Deserialize)]
pub struct UpdateRoleRequest {
    pub name: Option<String>,
    #[serde(default)]
    pub rules: Option<Vec<PermissionRule>>,
}

pub async fn update_role(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, role_id)): Path<(i64, String)>,
    Json(payload): Json<UpdateRoleRequest>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;
    let role_id = role_id
        .parse::<i64>()
        .map_err(|_| ApiError::Validation("invalid role id".to_owned()))?;
    let roles = crate::authz::ensure_project_roles(&state.db, project_id).await?;
    let role = roles
        .iter()
        .find(|role| role.id == role_id)
        .cloned()
        .ok_or(ApiError::NotFound)?;
    if role.name == OWNER_ROLE_NAME {
        return Err(ApiError::Validation(
            "the @owner role cannot be modified".to_owned(),
        ));
    }

    let mut active: project_role::ActiveModel = role.clone().into();
    if let Some(name) = &payload.name {
        if role.name == MEMBER_ROLE_NAME {
            return Err(ApiError::Validation(
                "the @member role cannot be renamed".to_owned(),
            ));
        }
        let normalized = normalize_role_name(name)?;
        if roles
            .iter()
            .any(|other| other.id != role.id && other.name == normalized)
        {
            return Err(ApiError::Conflict(
                "a role with that name already exists".to_owned(),
            ));
        }
        active.name = Set(normalized);
    }
    if let Some(rules) = &payload.rules {
        let rules = normalize_rules(rules);
        active.permissions = Set(Some(rules_to_value(&rules)));
    }
    active.updated_at = Set(Utc::now().fixed_offset());
    let updated = active.update(&state.db).await?;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "role.update",
        Some(updated.id.to_string()),
        json!({ "name": updated.name, "rules": payload.rules }),
    )
    .await;

    let roles = crate::authz::ensure_project_roles(&state.db, project_id).await?;
    let response = role_response(&roles, &updated)?;
    Ok(Json(json!({ "role": response })))
}

pub async fn delete_role(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, role_id)): Path<(i64, String)>,
) -> ApiResult<StatusCode> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;
    let role_id = role_id
        .parse::<i64>()
        .map_err(|_| ApiError::Validation("invalid role id".to_owned()))?;
    let roles = crate::authz::ensure_project_roles(&state.db, project_id).await?;
    let role = roles
        .iter()
        .find(|role| role.id == role_id)
        .cloned()
        .ok_or(ApiError::NotFound)?;
    if role.name == OWNER_ROLE_NAME || role.name == MEMBER_ROLE_NAME {
        return Err(ApiError::Validation(
            "default roles cannot be deleted".to_owned(),
        ));
    }
    project_role::Entity::delete_by_id(role.id)
        .exec(&state.db)
        .await?;

    let memberships = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .all(&state.db)
        .await?;
    for member in memberships {
        let mut role_ids = crate::authz::membership_role_ids(&member)?;
        let before = role_ids.len();
        role_ids.retain(|id| id != &role_id.to_string());
        if role_ids.len() == before {
            continue;
        }
        let top_name = crate::authz::top_role(&roles, &role_ids)
            .filter(|r| r.id != role.id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| MEMBER_ROLE_NAME.to_owned());
        let mut active: membership::ActiveModel = member.into();
        active.roles = Set(Some(serde_json::json!(role_ids)));
        active.role = Set(top_name);
        active.update(&state.db).await?;
    }
    let remaining = crate::authz::ensure_project_roles(&state.db, project_id).await?;
    crate::authz::normalize_role_positions(&state.db, project_id, &remaining).await?;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "role.delete",
        Some(role_id.to_string()),
        json!({ "name": role.name }),
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct ReorderRolesRequest {
    /// Custom role ids ordered from highest to lowest precedence.
    pub role_ids: Vec<String>,
}

pub async fn reorder_roles(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(project_id): Path<i64>,
    Json(payload): Json<ReorderRolesRequest>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;
    let roles = crate::authz::ensure_project_roles(&state.db, project_id).await?;
    let custom: Vec<&project_role::Model> = roles
        .iter()
        .filter(|r| r.name != OWNER_ROLE_NAME && r.name != MEMBER_ROLE_NAME)
        .collect();
    let mut requested: Vec<i64> = Vec::new();
    for id in &payload.role_ids {
        let id = id
            .parse::<i64>()
            .map_err(|_| ApiError::Validation("invalid role id".to_owned()))?;
        if requested.contains(&id) {
            return Err(ApiError::Validation("duplicate role id".to_owned()));
        }
        requested.push(id);
    }
    let mut expected: Vec<i64> = custom.iter().map(|r| r.id).collect();
    let mut requested_sorted = requested.clone();
    expected.sort_unstable();
    requested_sorted.sort_unstable();
    if expected != requested_sorted {
        return Err(ApiError::Validation(
            "role_ids must include every custom role exactly once".to_owned(),
        ));
    }
    let now = Utc::now().fixed_offset();
    for (index, role_id) in requested.iter().enumerate() {
        let role = roles
            .iter()
            .find(|r| r.id == *role_id)
            .cloned()
            .ok_or(ApiError::NotFound)?;
        let mut active: project_role::ActiveModel = role.into();
        active.position = Set((index + 1) as i32);
        active.updated_at = Set(now);
        active.update(&state.db).await?;
    }
    let refreshed = crate::authz::ensure_project_roles(&state.db, project_id).await?;
    crate::authz::normalize_role_positions(&state.db, project_id, &refreshed).await?;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "role.reorder",
        None,
        json!({ "role_ids": payload.role_ids }),
    )
    .await;

    let roles = role_responses(&state.db, project_id).await?;
    Ok(Json(json!({ "roles": roles })))
}
