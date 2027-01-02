//! Project invitation endpoints.

use super::*;

#[derive(Debug, Serialize)]
pub(super) struct InvitationResponse {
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

pub(super) fn default_invitation_role() -> String {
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
