//! Project members and per-member permission rule endpoints.

use super::*;

#[derive(Debug, Serialize)]
pub(super) struct MemberResponse {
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
