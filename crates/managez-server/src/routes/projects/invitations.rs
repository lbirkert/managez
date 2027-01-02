//! Project invitation endpoints (email invitations and reusable invite links).

use managez_email::ProjectInvitationEmail;

use super::*;
use crate::mail::{app_base_url, send_mail};
use crate::settings::load_settings;

#[derive(Debug, Serialize)]
pub(super) struct InvitationResponse {
    #[serde(with = "managez_core::id::as_string")]
    id: i64,
    kind: String,
    email: String,
    role: String,
    role_ids: Vec<String>,
    max_usages: Option<i32>,
    uses: i32,
    guest_joins_allowed: bool,
    token: Option<String>,
    url: Option<String>,
    expires_at: chrono::DateTime<chrono::FixedOffset>,
    created_at: chrono::DateTime<chrono::FixedOffset>,
    expired: bool,
    exhausted: bool,
}

#[derive(Debug, Deserialize)]
pub struct CreateInvitationRequest {
    #[serde(default = "default_invitation_kind")]
    pub kind: String,
    pub email: Option<String>,
    #[serde(default)]
    pub role_ids: Vec<String>,
    pub max_usages: Option<i32>,
    #[serde(default)]
    pub guest_joins_allowed: bool,
    pub expires_in_hours: Option<i64>,
}

pub(super) fn default_invitation_kind() -> String {
    "email".to_owned()
}

fn invitation_url(
    state: &AppState,
    settings: &crate::settings::ServerSettings,
    token: &str,
) -> String {
    format!("{}/invite/{token}", app_base_url(&state.config, settings))
}

async fn validate_invitation_roles(
    state: &AppState,
    project_id: i64,
    role_ids: &[String],
) -> ApiResult<(Vec<String>, String)> {
    let roles = crate::authz::ensure_project_roles(&state.db, project_id).await?;
    let member = crate::authz::member_role(&roles)?.clone();
    let owner = roles
        .iter()
        .find(|r| r.name == OWNER_ROLE_NAME)
        .cloned()
        .ok_or(ApiError::Internal(anyhow::anyhow!(
            "owner role missing from project"
        )))?;
    let mut selected: Vec<String> = Vec::new();
    for raw in role_ids {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let id = raw
            .parse::<i64>()
            .map_err(|_| ApiError::Validation("invalid role id".to_owned()))?;
        let role = roles
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| ApiError::Validation("role does not belong to project".to_owned()))?;
        if role.id == member.id {
            continue;
        }
        if role.id == owner.id {
            return Err(ApiError::Validation(
                "owner role cannot be assigned".to_owned(),
            ));
        }
        if !selected.contains(&role.id.to_string()) {
            selected.push(role.id.to_string());
        }
    }
    let top_name = crate::authz::top_role(&roles, &selected)
        .map(|r| r.name.clone())
        .unwrap_or_else(|| MEMBER_ROLE_NAME.to_owned());
    Ok((selected, top_name))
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
        .order_by_desc(project_invitation::Column::CreatedAt)
        .all(&state.db)
        .await?;
    let settings = load_settings(&state.db).await?;
    let now = Utc::now().fixed_offset();
    let items: Vec<InvitationResponse> = invitations
        .into_iter()
        .filter(|i| {
            let email_pending = i.kind != "link" && i.accepted_at.is_none();
            let link_active = i.kind == "link" && i.max_usages.map(|m| i.uses < m).unwrap_or(true);
            (email_pending || link_active) && i.expires_at > now
        })
        .map(|i| InvitationResponse {
            id: i.id,
            kind: i.kind.clone(),
            email: i.email.clone(),
            role: i.role.clone(),
            role_ids: crate::authz::role_ids_from_value(&i.roles).unwrap_or_default(),
            max_usages: i.max_usages,
            uses: i.uses,
            guest_joins_allowed: i.guest_joins_allowed,
            url: i
                .token
                .as_deref()
                .map(|token| invitation_url(&state, &settings, token)),
            token: i.token.clone(),
            expires_at: i.expires_at,
            created_at: i.created_at,
            expired: i.expires_at <= now,
            exhausted: i.max_usages.map(|m| i.uses >= m).unwrap_or(false),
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
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::MembersManage,
    )
    .await?;

    let kind = match payload.kind.trim().to_lowercase().as_str() {
        "email" => "email".to_owned(),
        "link" => "link".to_owned(),
        _ => {
            return Err(ApiError::Validation(
                "kind must be email or link".to_owned(),
            ));
        }
    };
    let expires_in_hours = payload.expires_in_hours.unwrap_or(168);
    if !(1..=720).contains(&expires_in_hours) {
        return Err(ApiError::Validation(
            "expires_in_hours must be between 1 and 720".to_owned(),
        ));
    }
    if let Some(max) = payload.max_usages {
        if max <= 0 || max > 100_000 {
            return Err(ApiError::Validation(
                "max_usages must be between 1 and 100000".to_owned(),
            ));
        }
    }

    let email = if kind == "email" {
        let raw = payload.email.as_deref().unwrap_or("");
        let email = normalize_email(raw);
        if !is_valid_email(&email) {
            return Err(ApiError::Validation("invalid email address".to_owned()));
        }
        if email.ends_with(crate::routes::auth::GUEST_EMAIL_DOMAIN) {
            return Err(ApiError::Validation(
                "this email address is reserved for guest access".to_owned(),
            ));
        }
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
            .filter(project_invitation::Column::Kind.eq("email"))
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
        email
    } else {
        String::new()
    };

    let (role_ids, top_name) =
        validate_invitation_roles(&state, project_id, &payload.role_ids).await?;
    let max_usages = if kind == "email" {
        Some(1)
    } else {
        payload.max_usages
    };

    let token = crate::security::auth::generate_opaque_token();
    let invitation_id = next_id();
    let now = Utc::now().fixed_offset();
    let expires_at = (Utc::now() + chrono::Duration::hours(expires_in_hours)).fixed_offset();

    project_invitation::ActiveModel {
        id: Set(invitation_id),
        project_id: Set(project_id),
        email: Set(email.clone()),
        role: Set(top_name.clone()),
        kind: Set(kind.clone()),
        roles: Set(Some(serde_json::json!(role_ids))),
        max_usages: Set(max_usages),
        uses: Set(0),
        guest_joins_allowed: Set(if kind == "link" {
            payload.guest_joins_allowed
        } else {
            false
        }),
        token_hash: Set(crate::security::auth::hash_opaque_token(&token)),
        invited_by: Set(Some(auth_session.user.id)),
        expires_at: Set(expires_at),
        accepted_at: Set(None),
        accepted_by: Set(None),
        created_at: Set(now),
        token: Set(Some(token.clone())),
        ..Default::default()
    }
    .insert(&state.db)
    .await?;

    let settings = load_settings(&state.db).await?;
    let url = invitation_url(&state, &settings, &token);
    let mut mail_sent = false;
    if kind == "email" {
        if let Some(project) = project::Entity::find_by_id(project_id)
            .one(&state.db)
            .await?
        {
            let base = app_base_url(&state.config, &settings);
            let email_input = ProjectInvitationEmail {
                base_url: &base,
                token: &token,
                project_name: &project.name,
                inviter_name: &auth_session.user.display_name,
            };
            match managez_email::project_invitation(email_input) {
                Ok(rendered) => {
                    match send_mail(&state.config, &settings, &email, &rendered).await {
                        Ok(()) => mail_sent = true,
                        Err(err) => {
                            tracing::warn!(error = %err, invitation_id, "failed to send invitation mail");
                        }
                    }
                }
                Err(err) => {
                    tracing::warn!(error = %err, invitation_id, "failed to render invitation mail");
                }
            }
        }
    }

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "invitation.create",
        Some(invitation_id.to_string()),
        json!({
            "kind": kind,
            "email": email,
            "role": top_name,
            "role_ids": role_ids,
            "max_usages": max_usages,
            "guest_joins_allowed": payload.guest_joins_allowed,
        }),
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "invitation": {
                "id": invitation_id.to_string(),
                "kind": kind,
                "email": email,
                "role": top_name,
                "role_ids": role_ids,
                "max_usages": max_usages,
                "uses": 0,
                "guest_joins_allowed": if kind == "link" { payload.guest_joins_allowed } else { false },
                "token": token,
                "url": url,
                "expires_at": expires_at,
                "created_at": now,
                "expired": false,
                "exhausted": false,
            },
            "token": token,
            "url": url,
            "mail_sent": mail_sent,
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
        json!({ "kind": invitation.kind, "email": invitation.email }),
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}
