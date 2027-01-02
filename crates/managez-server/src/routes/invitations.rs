use crate::security::auth::{
    AuthError, hash_opaque_token, hash_password, is_valid_email, normalize_email,
};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use managez_core::next_id;
use managez_db::{membership, project, project_invitation, user};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, Set, TransactionTrait,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::AuthSession;
use crate::authz::audit;
use crate::error::{ApiError, ApiResult};
use crate::routes::auth::with_session_cookie;
use crate::routes::auth_email::send_verification_mail;
use crate::routes::util::{client_meta, validate_display_name, versioned_project_icon_url};
use crate::session::{build_session_cookie, create_session};
use crate::settings::load_settings;
use crate::state::AppState;

async fn load_valid_invitation(
    db: &impl ConnectionTrait,
    token: &str,
) -> ApiResult<project_invitation::Model> {
    let invitation = project_invitation::Entity::find()
        .filter(project_invitation::Column::TokenHash.eq(hash_opaque_token(token)))
        .one(db)
        .await?
        .ok_or(ApiError::NotFound)?;

    if invitation.accepted_at.is_some() || invitation.expires_at <= Utc::now().fixed_offset() {
        return Err(ApiError::NotFound);
    }
    Ok(invitation)
}

pub async fn preview_invitation(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> ApiResult<Json<Value>> {
    let invitation = load_valid_invitation(&state.db, &token).await?;
    let project = project::Entity::find_by_id(invitation.project_id)
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    Ok(Json(json!({
        "invitation": {
            "project_id": project.id.to_string(),
            "project_name": project.name,
            "project_slug": project.slug,
            "icon_url": versioned_project_icon_url(&state.db, project.id).await?,
            "email": invitation.email,
            "role": invitation.role,
            "expires_at": invitation.expires_at,
        }
    })))
}

pub async fn accept_invitation(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(token): Path<String>,
) -> ApiResult<Json<Value>> {
    let now = Utc::now().fixed_offset();
    let txn = state.db.begin().await?;
    let invitation = load_valid_invitation(&txn, &token).await?;

    if normalize_email(&auth_session.user.email) != invitation.email {
        return Err(ApiError::Forbidden);
    }

    let existing = membership::Entity::find()
        .filter(membership::Column::ProjectId.eq(invitation.project_id))
        .filter(membership::Column::UserId.eq(auth_session.user.id))
        .one(&txn)
        .await?;
    if existing.is_some() {
        return Err(ApiError::Conflict(
            "you are already a member of this project".to_owned(),
        ));
    }

    let project = project::Entity::find_by_id(invitation.project_id)
        .one(&txn)
        .await?
        .ok_or(ApiError::NotFound)?;

    membership::ActiveModel {
        id: Set(next_id()),
        project_id: Set(invitation.project_id),
        user_id: Set(auth_session.user.id),
        role: Set(invitation.role.clone()),
        permission_rules: Set(None),
        created_at: Set(now),
    }
    .insert(&txn)
    .await?;

    let invitation_id = invitation.id;
    let role_str = invitation.role.clone();
    let mut active: project_invitation::ActiveModel = invitation.into();
    active.accepted_at = Set(Some(now));
    active.accepted_by = Set(Some(auth_session.user.id));
    active.update(&txn).await?;

    audit(
        &txn,
        Some(project.id),
        Some(auth_session.user.id),
        "invitation.accept",
        Some(invitation_id.to_string()),
        json!({ "role": role_str }),
    )
    .await;

    txn.commit().await?;

    Ok(Json(json!({
        "project": {
            "id": project.id.to_string(),
            "name": project.name,
            "slug": project.slug,
            "role": role_str,
        }
    })))
}

#[derive(Debug, Deserialize)]
pub struct RegisterWithInvitationRequest {
    pub display_name: String,
    pub password: String,
}

fn auth_error_to_api(err: AuthError) -> ApiError {
    match err {
        AuthError::PasswordPolicy(msg) => ApiError::Validation(msg),
        other => ApiError::Internal(anyhow::anyhow!(other)),
    }
}

pub async fn register_with_invitation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Json(payload): Json<RegisterWithInvitationRequest>,
) -> ApiResult<Response> {
    let invitation = load_valid_invitation(&state.db, &token).await?;
    let email = normalize_email(&invitation.email);
    if !is_valid_email(&email) {
        return Err(ApiError::Validation("invalid invitation email".to_owned()));
    }
    if email == super::auth::GUEST_EMAIL {
        return Err(ApiError::Validation(
            "this email address is reserved for guest access".to_owned(),
        ));
    }
    let display_name = validate_display_name(&payload.display_name)?;
    let password_hash = hash_password(&payload.password).map_err(auth_error_to_api)?;

    let existing = user::Entity::find()
        .filter(user::Column::Email.eq(&email))
        .one(&state.db)
        .await?;
    if existing.is_some() {
        return Err(ApiError::Conflict(
            "an account with this email already exists; sign in to accept the invitation"
                .to_owned(),
        ));
    }

    let settings = load_settings(&state.db).await?;
    let needs_verification = settings.require_email_verification && settings.mail.enabled;
    let now = Utc::now().fixed_offset();
    let user_id = next_id();
    let role_str = invitation.role.clone();

    let txn = state.db.begin().await?;
    // Re-read inside the transaction to avoid two concurrent accepts.
    let invitation = load_valid_invitation(&txn, &token).await?;
    if invitation.email != email || invitation.role != role_str {
        return Err(ApiError::Conflict(
            "invitation changed while registering; try again".to_owned(),
        ));
    }
    let project = project::Entity::find_by_id(invitation.project_id)
        .one(&txn)
        .await?
        .ok_or(ApiError::NotFound)?;

    user::ActiveModel {
        id: Set(user_id),
        email: Set(email.clone()),
        password_hash: Set(Some(password_hash)),
        display_name: Set(display_name.clone()),
        is_active: Set(true),
        is_guest: Set(false),
        email_verified_at: Set(if needs_verification { None } else { Some(now) }),
        totp_secret: Set(None),
        totp_pending_secret: Set(None),
        totp_enabled: Set(false),
        totp_last_step: Set(None),
        totp_recovery_codes: Set(serde_json::json!([])),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&txn)
    .await?;

    membership::ActiveModel {
        id: Set(next_id()),
        project_id: Set(project.id),
        user_id: Set(user_id),
        role: Set(role_str.clone()),
        permission_rules: Set(None),
        created_at: Set(now),
    }
    .insert(&txn)
    .await?;

    let invitation_id = invitation.id;
    let mut active: project_invitation::ActiveModel = invitation.into();
    active.accepted_at = Set(Some(now));
    active.accepted_by = Set(Some(user_id));
    active.update(&txn).await?;

    let session_token = if needs_verification {
        None
    } else {
        let (ip, user_agent) = client_meta(&headers);
        Some(create_session(&txn, user_id, state.config.session_ttl_days, ip, user_agent).await?)
    };

    audit(
        &txn,
        Some(project.id),
        Some(user_id),
        "auth.register_invitation",
        Some(user_id.to_string()),
        json!({ "email": email, "project_id": project.id.to_string() }),
    )
    .await;
    audit(
        &txn,
        Some(project.id),
        Some(user_id),
        "invitation.accept",
        Some(invitation_id.to_string()),
        json!({ "role": role_str }),
    )
    .await;

    txn.commit().await?;

    let body = json!({
        "verification_required": needs_verification,
        "user": {
            "id": user_id.to_string(),
            "email": email,
            "display_name": display_name,
            "created_at": now,
        },
        "project": {
            "id": project.id.to_string(),
            "name": project.name,
            "slug": project.slug,
            "role": role_str,
        }
    });

    match session_token {
        Some(token) => {
            let cookie = build_session_cookie(
                &token,
                state.config.session_ttl_days * 86_400,
                state.config.cookie_secure,
            );
            Ok(with_session_cookie(StatusCode::CREATED, &body, cookie))
        }
        None => {
            if let Some(created) = user::Entity::find_by_id(user_id).one(&state.db).await? {
                if let Err(err) = send_verification_mail(&state, &created).await {
                    tracing::error!(error = %err, user_id, "failed to send verification mail");
                }
            }
            Ok((StatusCode::CREATED, Json(body)).into_response())
        }
    }
}
