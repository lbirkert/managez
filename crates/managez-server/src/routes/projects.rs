use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{Duration, Utc};
use managez_auth::{generate_opaque_token, hash_opaque_token, is_valid_email, normalize_email};
use managez_core::{
    Permission, PermissionRule, Role, effective_permissions, next_id, short_suffix,
};
use managez_db::{membership, project, project_dismissal, project_invitation, user};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::auth::AuthSession;
use crate::authz::{
    audit, membership_permissions, membership_role as role_from_membership, membership_rules,
    project_role_rules, require_permission,
};
use crate::error::{ApiError, ApiResult};
use crate::routes::util::{
    slugify, validate_project_name, versioned_avatar_url, versioned_project_icon_url,
};
use crate::state::AppState;

fn parse_role(role: &str) -> ApiResult<Role> {
    role.trim().parse::<Role>().map_err(|_| {
        ApiError::Validation("role must be one of owner, admin, operator, viewer".to_owned())
    })
}

async fn is_guest_user(state: &AppState, user_id: i64) -> ApiResult<bool> {
    Ok(user::Entity::find_by_id(user_id)
        .one(&state.db)
        .await?
        .map(|user| user.is_guest)
        .unwrap_or(false))
}

fn membership_role(membership: &membership::Model) -> ApiResult<Role> {
    role_from_membership(membership)
}

fn permission_strings(rules: &[PermissionRule]) -> ApiResult<()> {
    let _ = effective_permissions(Role::Viewer, rules);
    Ok(())
}

async fn permission_names(
    db: &sea_orm::DatabaseConnection,
    membership: &membership::Model,
) -> ApiResult<Vec<String>> {
    Ok(membership_permissions(db, membership)
        .await?
        .into_iter()
        .map(|permission| permission.as_str().to_owned())
        .collect())
}

#[derive(Debug, Serialize)]
struct ProjectSummary {
    #[serde(with = "managez_core::id::as_string")]
    id: i64,
    name: String,
    slug: String,
    icon_url: String,
    role: String,
    permissions: Vec<String>,
    shared: bool,
    dismissed: Option<String>,
}

pub async fn list_projects(
    State(state): State<AppState>,
    auth_session: AuthSession,
) -> ApiResult<Json<Value>> {
    let memberships = membership::Entity::find()
        .filter(membership::Column::UserId.eq(auth_session.user.id))
        .all(&state.db)
        .await?;
    let dismissals = project_dismissal::Entity::find()
        .filter(project_dismissal::Column::UserId.eq(auth_session.user.id))
        .all(&state.db)
        .await?;

    let mut projects = Vec::new();
    for membership in memberships {
        if let Some(project) = project::Entity::find_by_id(membership.project_id)
            .one(&state.db)
            .await?
        {
            let dismissed = dismissals
                .iter()
                .find(|d| d.project_id == project.id)
                .and_then(|d| match d.mode.as_str() {
                    "always" => Some("always".to_owned()),
                    "once" if d.session_id == Some(auth_session.session.id) => {
                        Some("once".to_owned())
                    }
                    _ => None,
                });
            projects.push(ProjectSummary {
                id: project.id,
                name: project.name,
                slug: project.slug,
                icon_url: versioned_project_icon_url(&state.db, project.id).await?,
                permissions: permission_names(&state.db, &membership).await?,
                shared: membership.role != "owner",
                role: membership.role,
                dismissed,
            });
        }
    }

    Ok(Json(json!({ "projects": projects })))
}

#[derive(Debug, Deserialize)]
pub struct CreateProjectRequest {
    pub name: String,
}

pub async fn create_project(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Json(payload): Json<CreateProjectRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    if auth_session.user.is_guest {
        return Err(ApiError::ForbiddenDetail(
            "guest accounts cannot create projects".to_owned(),
        ));
    }
    let name = validate_project_name(&payload.name)?;
    let base_slug = slugify(&name, "project");

    let now = Utc::now().fixed_offset();
    let project_id = next_id();
    let txn = state.db.begin().await?;

    let mut slug = base_slug.clone();
    for _ in 0..5 {
        let exists = project::Entity::find()
            .filter(project::Column::Slug.eq(&slug))
            .one(&txn)
            .await?
            .is_some();
        if !exists {
            break;
        }
        let suffix = short_suffix(8);
        slug = format!("{base_slug}-{suffix}");
    }

    project::ActiveModel {
        id: Set(project_id),
        name: Set(name.clone()),
        slug: Set(slug.clone()),
        role_rules: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&txn)
    .await?;

    membership::ActiveModel {
        id: Set(next_id()),
        project_id: Set(project_id),
        user_id: Set(auth_session.user.id),
        role: Set(Role::Owner.as_str().to_owned()),
        permission_rules: Set(None),
        created_at: Set(now),
    }
    .insert(&txn)
    .await?;

    audit(
        &txn,
        Some(project_id),
        Some(auth_session.user.id),
        "project.create",
        Some(project_id.to_string()),
        json!({ "name": name }),
    )
    .await;

    txn.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "project": {
                "id": project_id.to_string(),
                "name": name,
                "slug": slug,
                "icon_url": versioned_project_icon_url(&state.db, project_id).await?,
                "role": Role::Owner.as_str(),
                "permissions": Permission::ALL.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
                "shared": false,
                "dismissed": null,
            }
        })),
    ))
}

#[derive(Debug, Deserialize)]
pub struct UpdateProjectRequest {
    pub name: String,
}

pub async fn update_project(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(project_id): Path<i64>,
    Json(payload): Json<UpdateProjectRequest>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::ProjectManage,
    )
    .await?;

    let name = validate_project_name(&payload.name)?;
    let project = project::Entity::find_by_id(project_id)
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    let mut active: project::ActiveModel = project.into();
    active.name = Set(name.clone());
    active.updated_at = Set(Utc::now().fixed_offset());
    let updated = active.update(&state.db).await?;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "project.update",
        Some(project_id.to_string()),
        json!({ "name": name }),
    )
    .await;

    Ok(Json(json!({
        "project": {
            "id": updated.id.to_string(),
            "name": updated.name,
            "slug": updated.slug,
            "icon_url": versioned_project_icon_url(&state.db, updated.id).await?,
        }
    })))
}

pub async fn delete_project(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(project_id): Path<i64>,
) -> ApiResult<StatusCode> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::ProjectManage,
    )
    .await?;

    let project = project::Entity::find_by_id(project_id)
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    project::Entity::delete_by_id(project_id)
        .exec(&state.db)
        .await?;

    // Recorded without a project id: the project cascade already removed
    // project-scoped audit rows.
    audit(
        &state.db,
        None,
        Some(auth_session.user.id),
        "project.delete",
        Some(project_id.to_string()),
        json!({ "name": project.name, "slug": project.slug }),
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
struct MemberResponse {
    #[serde(with = "managez_core::id::as_string")]
    user_id: i64,
    email: String,
    display_name: String,
    avatar_url: String,
    role: String,
    is_guest: bool,
    permission_rules: Vec<PermissionRule>,
    permissions: Vec<String>,
    created_at: chrono::DateTime<chrono::FixedOffset>,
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
            members.push(MemberResponse {
                user_id: user.id,
                email: user.email.clone(),
                display_name: user.display_name,
                avatar_url: versioned_avatar_url(&state.db, "user", user.id).await?,
                role: membership.role.clone(),
                is_guest: user.is_guest,
                permission_rules: membership_rules(&membership)?,
                permissions: permission_names(&state.db, &membership).await?,
                created_at: membership.created_at,
            });
        }
    }

    Ok(Json(json!({ "members": members })))
}

#[derive(Debug, Serialize)]
struct RoleResponse {
    role: String,
    permissions: Vec<String>,
    rules: Vec<PermissionRule>,
}

fn role_response(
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

async fn owner_count(db: &impl sea_orm::ConnectionTrait, project_id: i64) -> ApiResult<u64> {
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
    if member.role == Role::Owner.as_str() {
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
    let actor_role = membership_role(&actor_membership)?;

    let target = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(project_id))
        .filter(membership::Column::UserId.eq(user_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    let target_role = membership_role(&target)?;

    if !actor_role.can_manage_member(target_role) {
        return Err(ApiError::Forbidden);
    }
    if target_role == Role::Owner && owner_count(&state.db, project_id).await? <= 1 {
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
        json!({ "role": target_role.as_str() }),
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
struct InvitationResponse {
    #[serde(with = "managez_core::id::as_string")]
    id: i64,
    email: String,
    role: String,
    expires_at: chrono::DateTime<chrono::FixedOffset>,
    created_at: chrono::DateTime<chrono::FixedOffset>,
    expired: bool,
}

#[derive(Debug, Deserialize)]
pub struct CreateInvitationRequest {
    pub email: String,
    #[serde(default = "default_invitation_role")]
    pub role: String,
    pub expires_in_hours: Option<i64>,
}

fn default_invitation_role() -> String {
    Role::Viewer.as_str().to_owned()
}

pub async fn list_invitations(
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

    let invitations = project_invitation::Entity::find()
        .filter(project_invitation::Column::ProjectId.eq(project_id))
        .filter(project_invitation::Column::AcceptedAt.is_null())
        .order_by_desc(project_invitation::Column::CreatedAt)
        .all(&state.db)
        .await?;

    let now = Utc::now().fixed_offset();
    let items: Vec<InvitationResponse> = invitations
        .into_iter()
        .map(|i| InvitationResponse {
            id: i.id,
            email: i.email,
            role: i.role,
            expires_at: i.expires_at,
            created_at: i.created_at,
            expired: i.expires_at <= now,
        })
        .collect();

    Ok(Json(json!({ "invitations": items })))
}

pub async fn create_invitation(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(project_id): Path<i64>,
    Json(payload): Json<CreateInvitationRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let actor_membership = require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;
    let actor_role = membership_role(&actor_membership)?;

    let email = normalize_email(&payload.email);
    if !is_valid_email(&email) {
        return Err(ApiError::Validation("invalid email address".to_owned()));
    }
    if email == crate::routes::auth::GUEST_EMAIL {
        return Err(ApiError::Validation(
            "this email address is reserved for guest access".to_owned(),
        ));
    }
    let role = parse_role(&payload.role)?;
    if !actor_role.can_assign(role) {
        return Err(ApiError::Forbidden);
    }

    let expires_in_hours = payload.expires_in_hours.unwrap_or(168);
    if !(1..=720).contains(&expires_in_hours) {
        return Err(ApiError::Validation(
            "expires_in_hours must be between 1 and 720".to_owned(),
        ));
    }

    // Already a member?
    if let Some(existing_user) = user::Entity::find()
        .filter(user::Column::Email.eq(&email))
        .one(&state.db)
        .await?
    {
        let already_member = membership::Entity::find()
            .filter(membership::Column::ProjectId.eq(project_id))
            .filter(membership::Column::UserId.eq(existing_user.id))
            .one(&state.db)
            .await?
            .is_some();
        if already_member {
            return Err(ApiError::Conflict(
                "user is already a member of this project".to_owned(),
            ));
        }
    }

    let now = Utc::now().fixed_offset();
    let pending = project_invitation::Entity::find()
        .filter(project_invitation::Column::ProjectId.eq(project_id))
        .filter(project_invitation::Column::Email.eq(&email))
        .filter(project_invitation::Column::AcceptedAt.is_null())
        .filter(project_invitation::Column::ExpiresAt.gt(now))
        .one(&state.db)
        .await?;
    if pending.is_some() {
        return Err(ApiError::Conflict(
            "a pending invitation already exists for this email".to_owned(),
        ));
    }

    let token = generate_opaque_token();
    let invitation_id = next_id();
    let expires_at = (Utc::now() + Duration::hours(expires_in_hours)).fixed_offset();

    project_invitation::ActiveModel {
        id: Set(invitation_id),
        project_id: Set(project_id),
        email: Set(email.clone()),
        role: Set(role.as_str().to_owned()),
        token_hash: Set(hash_opaque_token(&token)),
        invited_by: Set(Some(auth_session.user.id)),
        expires_at: Set(expires_at),
        accepted_at: Set(None),
        accepted_by: Set(None),
        created_at: Set(now),
    }
    .insert(&state.db)
    .await?;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "invitation.create",
        Some(invitation_id.to_string()),
        json!({ "email": email, "role": role.as_str() }),
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "invitation": {
                "id": invitation_id.to_string(),
                "email": email,
                "role": role.as_str(),
                "expires_at": expires_at,
                "created_at": now,
                "expired": false,
            },
            "token": token,
        })),
    ))
}

pub async fn revoke_invitation(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, invitation_id)): Path<(i64, i64)>,
) -> ApiResult<StatusCode> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;

    let invitation = project_invitation::Entity::find()
        .filter(project_invitation::Column::Id.eq(invitation_id))
        .filter(project_invitation::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    project_invitation::Entity::delete_by_id(invitation.id)
        .exec(&state.db)
        .await?;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "invitation.revoke",
        Some(invitation_id.to_string()),
        json!({ "email": invitation.email, "role": invitation.role }),
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}
