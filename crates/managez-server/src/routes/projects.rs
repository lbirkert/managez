mod dismiss;
mod invitations;
mod members;
mod roles;
pub use dismiss::*;
pub use invitations::*;
pub use members::*;
pub use roles::*;

use crate::security::auth::{is_valid_email, normalize_email};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::Utc;
use managez_core::{Permission, PermissionRule, next_id, short_suffix};
use managez_db::{membership, project, project_dismissal, project_invitation, project_role, user};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::auth::AuthSession;
use crate::authz::{
    MEMBER_ROLE_NAME, OWNER_ROLE_NAME, audit, default_member_rules, is_owner_assignment,
    load_membership_roles, membership_permissions, membership_rules, require_permission,
    rules_to_value, top_role,
};
use crate::error::{ApiError, ApiResult};
use crate::routes::util::{
    slugify, validate_project_name, versioned_avatar_url, versioned_project_icon_url,
};
use crate::state::AppState;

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

async fn membership_role_name(
    db: &sea_orm::DatabaseConnection,
    membership: &membership::Model,
) -> ApiResult<(String, bool)> {
    let (fresh, roles) = load_membership_roles(db, membership).await?;
    let role_ids = crate::authz::membership_role_ids(&fresh)?;
    let owner = is_owner_assignment(&roles, &role_ids);
    let name = top_role(&roles, &role_ids)
        .map(|role| role.name.clone())
        .unwrap_or_else(|| MEMBER_ROLE_NAME.to_owned());
    Ok((name, owner))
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
            let (role, owner) = membership_role_name(&state.db, &membership).await?;
            projects.push(ProjectSummary {
                id: project.id,
                name: project.name,
                slug: project.slug,
                icon_url: versioned_project_icon_url(&state.db, project.id).await?,
                permissions: permission_names(&state.db, &membership).await?,
                shared: !owner,
                role,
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

    let owner_role_id = next_id();
    let member_role_id = next_id();
    project_role::ActiveModel {
        id: Set(owner_role_id),
        project_id: Set(project_id),
        name: Set(OWNER_ROLE_NAME.to_owned()),
        position: Set(0),
        permissions: Set(Some(rules_to_value(&[]))),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&txn)
    .await?;
    project_role::ActiveModel {
        id: Set(member_role_id),
        project_id: Set(project_id),
        name: Set(MEMBER_ROLE_NAME.to_owned()),
        position: Set(1),
        permissions: Set(Some(rules_to_value(&default_member_rules()))),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&txn)
    .await?;

    membership::ActiveModel {
        id: Set(next_id()),
        project_id: Set(project_id),
        user_id: Set(auth_session.user.id),
        role: Set(OWNER_ROLE_NAME.to_owned()),
        roles: Set(Some(serde_json::json!([owner_role_id.to_string()]))),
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
                "role": OWNER_ROLE_NAME,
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
