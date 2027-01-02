use crate::security::auth::{
    AuthError, hash_password, is_valid_email, normalize_email, verify_password,
};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use managez_core::next_id;
use managez_db::{membership, project, session, user};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::auth::AuthSession;
use crate::authz::{
    MEMBER_ROLE_NAME, audit, is_owner_assignment, load_membership_roles, membership_permissions,
    membership_role_ids, top_role,
};
use crate::error::{ApiError, ApiResult};
use crate::routes::auth_email::{ensure_email_verified, send_verification_mail};
use crate::routes::util::{
    client_meta, validate_display_name, versioned_avatar_url, versioned_project_icon_url,
};
use crate::session::{build_session_cookie, clear_session_cookie, create_session, destroy_session};
use crate::settings::load_settings;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    pub email: String,
    pub password: String,
    pub display_name: String,
}

pub const GUEST_EMAIL_DOMAIN: &str = "@guests.managez.local";

#[derive(Debug, Deserialize)]
pub struct GuestLoginRequest {
    pub display_name: String,
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct UpdateProfileRequest {
    pub display_name: String,
}

#[derive(Debug, Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: Option<String>,
    pub new_password: String,
}

#[derive(Debug, Serialize)]
pub struct UserResponse {
    #[serde(with = "managez_core::id::as_string")]
    pub id: i64,
    pub email: String,
    pub display_name: String,
    pub avatar_url: String,
    pub two_factor_enabled: bool,
    pub email_verified: bool,
    pub is_guest: bool,
    pub created_at: chrono::DateTime<chrono::FixedOffset>,
}

impl UserResponse {
    pub(crate) async fn load(
        db: &impl sea_orm::ConnectionTrait,
        user: &user::Model,
    ) -> ApiResult<Self> {
        Ok(Self {
            id: user.id,
            email: user.email.clone(),
            display_name: user.display_name.clone(),
            avatar_url: versioned_avatar_url(db, "user", user.id).await?,
            two_factor_enabled: user.totp_enabled,
            email_verified: user.email_verified_at.is_some(),
            is_guest: user.is_guest,
            created_at: user.created_at,
        })
    }
}

pub(crate) fn auth_error_to_api(err: AuthError) -> ApiError {
    match err {
        AuthError::PasswordPolicy(msg) => ApiError::Validation(msg),
        other => ApiError::Internal(anyhow::anyhow!(other)),
    }
}

pub(crate) fn with_session_cookie(
    status: StatusCode,
    body: &impl Serialize,
    cookie: String,
) -> Response {
    let mut response = (status, Json(body)).into_response();
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().append(SET_COOKIE, value);
    }
    response
}

pub(crate) fn reject_guest(auth_session: &AuthSession) -> ApiResult<()> {
    if auth_session.user.is_guest {
        return Err(ApiError::ForbiddenDetail(
            "guest accounts cannot be modified".to_owned(),
        ));
    }
    Ok(())
}

/// Create a temporary guest account and sign it in when guest access is enabled.
pub async fn guest_login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<GuestLoginRequest>,
) -> ApiResult<Response> {
    let settings = load_settings(&state.db).await?;
    if !settings.guest_access_enabled {
        return Err(ApiError::ForbiddenDetail(
            "guest access is disabled on this server".to_owned(),
        ));
    }
    let display_name = validate_display_name(&payload.display_name)?;
    let now = Utc::now().fixed_offset();
    let guest_id = next_id();
    let email = format!("guest-{guest_id}{GUEST_EMAIL_DOMAIN}");
    let guest = user::ActiveModel {
        id: Set(guest_id),
        email: Set(email),
        password_hash: Set(None),
        display_name: Set(display_name),
        is_active: Set(true),
        is_guest: Set(true),
        email_verified_at: Set(Some(now)),
        totp_secret: Set(None),
        totp_pending_secret: Set(None),
        totp_enabled: Set(false),
        totp_last_step: Set(None),
        totp_recovery_codes: Set(json!([])),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await?;
    let (ip, user_agent) = client_meta(&headers);
    let token = create_session(
        &state.db,
        guest.id,
        state.config.session_ttl_days,
        ip,
        user_agent,
    )
    .await?;
    audit(
        &state.db,
        None,
        Some(guest.id),
        "auth.guest_login",
        Some(guest.id.to_string()),
        json!({}),
    )
    .await;
    let cookie = build_session_cookie(
        &token,
        state.config.session_ttl_days * 86_400,
        state.config.cookie_secure,
    );
    let user_response = UserResponse::load(&state.db, &guest).await?;
    Ok(with_session_cookie(
        StatusCode::OK,
        &json!({ "user": user_response }),
        cookie,
    ))
}

/// Register a new user and sign them in. Projects are created separately.
pub async fn register(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<RegisterRequest>,
) -> ApiResult<Response> {
    let settings = load_settings(&state.db).await?;
    if !settings.allow_registration {
        return Err(ApiError::ForbiddenDetail(
            "registration is disabled on this server".to_owned(),
        ));
    }
    let needs_verification = settings.require_email_verification && settings.mail.enabled;
    let email = normalize_email(&payload.email);
    if !is_valid_email(&email) {
        return Err(ApiError::Validation("invalid email address".to_owned()));
    }
    if email.ends_with(GUEST_EMAIL_DOMAIN) {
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
        return Err(ApiError::Conflict("email already registered".to_owned()));
    }

    let now = Utc::now().fixed_offset();
    let user_id = next_id();

    let txn = state.db.begin().await?;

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
        totp_recovery_codes: Set(json!([])),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&txn)
    .await?;

    let session_token = if needs_verification {
        None
    } else {
        let (ip, user_agent) = client_meta(&headers);
        Some(create_session(&txn, user_id, state.config.session_ttl_days, ip, user_agent).await?)
    };

    audit(
        &txn,
        None,
        Some(user_id),
        "auth.register",
        Some(user_id.to_string()),
        json!({ "email": email }),
    )
    .await;

    txn.commit().await?;

    let body = json!({
        "verification_required": needs_verification,
        "user": {
            "id": user_id.to_string(),
            "email": email,
            "display_name": display_name,
            "avatar_url": versioned_avatar_url(&state.db, "user", user_id).await?,
            "two_factor_enabled": false,
            "email_verified": !needs_verification,
            "is_guest": false,
            "created_at": now,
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

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<LoginRequest>,
) -> ApiResult<Response> {
    let email = normalize_email(&payload.email);

    let user = user::Entity::find()
        .filter(user::Column::Email.eq(&email))
        .one(&state.db)
        .await?;

    // Compare against a dummy hash when the user does not exist to keep
    // response timing roughly constant (basic username enumeration hygiene).
    let dummy_hash = "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$7hV6d0m7b6y1s5oM3xWp3H4p0f7oQ8sG6bKX9m2vJ0Y";
    let Some(user) = user else {
        let _ = verify_password(&payload.password, dummy_hash);
        return Err(ApiError::Unauthorized);
    };

    let Some(stored_hash) = user.password_hash.as_deref() else {
        let _ = verify_password(&payload.password, dummy_hash);
        return Err(ApiError::Unauthorized);
    };

    if verify_password(&payload.password, stored_hash).is_err() {
        return Err(ApiError::Unauthorized);
    }
    if !user.is_active {
        return Err(ApiError::Unauthorized);
    }
    ensure_email_verified(&state, &user).await?;

    if user.totp_enabled {
        let challenge_token = super::auth_security::create_challenge(
            &state.db,
            user.id,
            super::auth_security::CHALLENGE_TOTP_LOGIN,
            None,
        )
        .await?;
        return Ok((
            StatusCode::OK,
            Json(json!({
                "two_factor_required": true,
                "challenge_token": challenge_token,
            })),
        )
            .into_response());
    }

    let (ip, user_agent) = client_meta(&headers);
    let token = create_session(
        &state.db,
        user.id,
        state.config.session_ttl_days,
        ip,
        user_agent,
    )
    .await?;

    audit(
        &state.db,
        None,
        Some(user.id),
        "auth.login",
        Some(user.id.to_string()),
        json!({}),
    )
    .await;

    let cookie = build_session_cookie(
        &token,
        state.config.session_ttl_days * 86_400,
        state.config.cookie_secure,
    );

    let user_response = UserResponse::load(&state.db, &user).await?;
    Ok(with_session_cookie(
        StatusCode::OK,
        &json!({ "user": user_response }),
        cookie,
    ))
}

pub async fn logout(
    State(state): State<AppState>,
    auth_session: AuthSession,
) -> ApiResult<Response> {
    destroy_session(&state.db, &auth_session.raw_token).await?;
    let cookie = clear_session_cookie(state.config.cookie_secure);
    Ok(with_session_cookie(
        StatusCode::OK,
        &json!({ "ok": true }),
        cookie,
    ))
}

#[derive(Debug, Serialize)]
struct ProjectMembershipResponse {
    #[serde(with = "managez_core::id::as_string")]
    project_id: i64,
    project_name: String,
    project_slug: String,
    icon_url: String,
    role: String,
    role_ids: Vec<String>,
    permissions: Vec<String>,
    shared: bool,
}

pub async fn me(
    State(state): State<AppState>,
    auth_session: AuthSession,
) -> ApiResult<Json<Value>> {
    let memberships = membership::Entity::find()
        .filter(membership::Column::UserId.eq(auth_session.user.id))
        .all(&state.db)
        .await?;

    let mut items = Vec::new();
    for membership in memberships {
        if let Some(project) = project::Entity::find_by_id(membership.project_id)
            .one(&state.db)
            .await?
        {
            let permissions = membership_permissions(&state.db, &membership)
                .await?
                .into_iter()
                .map(|permission| permission.as_str().to_owned())
                .collect();
            let (fresh, roles) = load_membership_roles(&state.db, &membership).await?;
            let role_ids = membership_role_ids(&fresh)?;
            let shared = !is_owner_assignment(&roles, &role_ids);
            let role = top_role(&roles, &role_ids)
                .map(|r| r.name.clone())
                .unwrap_or_else(|| MEMBER_ROLE_NAME.to_owned());
            items.push(ProjectMembershipResponse {
                project_id: project.id,
                project_name: project.name,
                project_slug: project.slug,
                icon_url: versioned_project_icon_url(&state.db, project.id).await?,
                role,
                role_ids,
                permissions,
                shared,
            });
        }
    }

    let user_response = UserResponse::load(&state.db, &auth_session.user).await?;
    Ok(Json(json!({
        "user": user_response,
        "projects": items,
    })))
}

pub async fn update_me(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Json(payload): Json<UpdateProfileRequest>,
) -> ApiResult<Json<Value>> {
    reject_guest(&auth_session)?;
    let display_name = validate_display_name(&payload.display_name)?;
    let mut active: user::ActiveModel = auth_session.user.clone().into();
    active.display_name = Set(display_name);
    active.updated_at = Set(Utc::now().fixed_offset());
    let updated = active.update(&state.db).await?;

    audit(
        &state.db,
        None,
        Some(updated.id),
        "auth.profile_update",
        Some(updated.id.to_string()),
        json!({}),
    )
    .await;

    let user_response = UserResponse::load(&state.db, &updated).await?;
    Ok(Json(json!({ "user": user_response })))
}

pub async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    auth_session: AuthSession,
    Json(payload): Json<ChangePasswordRequest>,
) -> ApiResult<Response> {
    reject_guest(&auth_session)?;
    match auth_session.user.password_hash.as_deref() {
        Some(stored) => {
            let current = payload.current_password.as_deref().unwrap_or_default();
            if verify_password(current, stored).is_err() {
                return Err(ApiError::Validation(
                    "current password is incorrect".to_owned(),
                ));
            }
        }
        None => {
            if payload
                .current_password
                .as_deref()
                .is_some_and(|v| !v.is_empty())
            {
                return Err(ApiError::Validation(
                    "current password is incorrect".to_owned(),
                ));
            }
        }
    }

    let new_hash = hash_password(&payload.new_password).map_err(auth_error_to_api)?;
    let now = Utc::now().fixed_offset();

    let txn = state.db.begin().await?;

    let mut active: user::ActiveModel = auth_session.user.clone().into();
    active.password_hash = Set(Some(new_hash));
    active.updated_at = Set(now);
    active.update(&txn).await?;

    // Invalidate every existing session, then issue a fresh one for this
    // client so a password change cannot leave old sessions alive.
    session::Entity::delete_many()
        .filter(session::Column::UserId.eq(auth_session.user.id))
        .exec(&txn)
        .await?;

    let (ip, user_agent) = client_meta(&headers);
    let token = create_session(
        &txn,
        auth_session.user.id,
        state.config.session_ttl_days,
        ip,
        user_agent,
    )
    .await?;

    audit(
        &txn,
        None,
        Some(auth_session.user.id),
        "auth.password_change",
        Some(auth_session.user.id.to_string()),
        json!({}),
    )
    .await;

    txn.commit().await?;

    let cookie = build_session_cookie(
        &token,
        state.config.session_ttl_days * 86_400,
        state.config.cookie_secure,
    );
    Ok(with_session_cookie(
        StatusCode::OK,
        &json!({ "ok": true }),
        cookie,
    ))
}

pub async fn list_sessions(
    State(state): State<AppState>,
    auth_session: AuthSession,
) -> ApiResult<Json<Value>> {
    let mut query =
        session::Entity::find().filter(session::Column::UserId.eq(auth_session.user.id));
    if auth_session.user.is_guest {
        query = query.filter(session::Column::Id.eq(auth_session.session.id));
    }
    let sessions = query
        .order_by_desc(session::Column::CreatedAt)
        .all(&state.db)
        .await?;

    let now = Utc::now().fixed_offset();
    let items: Vec<Value> = sessions
        .into_iter()
        .map(|s| {
            json!({
                "id": s.id.to_string(),
                "created_at": s.created_at,
                "last_used_at": s.last_used_at,
                "expires_at": s.expires_at,
                "ip_address": s.ip_address,
                "user_agent": s.user_agent,
                "current": s.id == auth_session.session.id,
                "expired": s.expires_at <= now,
            })
        })
        .collect();

    Ok(Json(json!({ "sessions": items })))
}

pub async fn revoke_session(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(session_id): Path<i64>,
) -> ApiResult<Response> {
    if auth_session.user.is_guest && session_id != auth_session.session.id {
        return Err(ApiError::ForbiddenDetail(
            "guest accounts cannot revoke other sessions".to_owned(),
        ));
    }
    let result = session::Entity::delete_many()
        .filter(session::Column::Id.eq(session_id))
        .filter(session::Column::UserId.eq(auth_session.user.id))
        .exec(&state.db)
        .await?;
    if result.rows_affected == 0 {
        return Err(ApiError::NotFound);
    }

    audit(
        &state.db,
        None,
        Some(auth_session.user.id),
        "auth.session_revoke",
        Some(session_id.to_string()),
        json!({}),
    )
    .await;

    if session_id == auth_session.session.id {
        let cookie = clear_session_cookie(state.config.cookie_secure);
        return Ok(with_session_cookie(
            StatusCode::OK,
            &json!({ "ok": true }),
            cookie,
        ));
    }
    Ok((StatusCode::OK, Json(json!({ "ok": true }))).into_response())
}

pub async fn revoke_other_sessions(
    State(state): State<AppState>,
    auth_session: AuthSession,
) -> ApiResult<Json<Value>> {
    if auth_session.user.is_guest {
        return Err(ApiError::ForbiddenDetail(
            "guest accounts cannot revoke other sessions".to_owned(),
        ));
    }
    let result = session::Entity::delete_many()
        .filter(session::Column::UserId.eq(auth_session.user.id))
        .filter(session::Column::Id.ne(auth_session.session.id))
        .exec(&state.db)
        .await?;

    audit(
        &state.db,
        None,
        Some(auth_session.user.id),
        "auth.sessions_revoke_others",
        Some(auth_session.user.id.to_string()),
        json!({ "revoked": result.rows_affected }),
    )
    .await;

    Ok(Json(json!({ "ok": true, "revoked": result.rows_affected })))
}
