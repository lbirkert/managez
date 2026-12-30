use axum::Json;
use axum::extract::State;
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use mangez_auth::{AuthError, hash_password, is_valid_email, normalize_email, verify_password};
use mangez_core::Role;
use mangez_db::{membership, organization, user};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set, TransactionTrait};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth::AuthSession;
use crate::authz::audit;
use crate::error::{ApiError, ApiResult};
use crate::session::{build_session_cookie, clear_session_cookie, create_session, destroy_session};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    pub email: String,
    pub password: String,
    pub display_name: String,
    pub organization_name: String,
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Serialize)]
struct UserResponse {
    id: Uuid,
    email: String,
    display_name: String,
}

impl From<&user::Model> for UserResponse {
    fn from(user: &user::Model) -> Self {
        Self {
            id: user.id,
            email: user.email.clone(),
            display_name: user.display_name.clone(),
        }
    }
}

fn auth_error_to_api(err: AuthError) -> ApiError {
    match err {
        AuthError::PasswordPolicy(msg) => ApiError::Validation(msg),
        other => ApiError::Internal(anyhow::anyhow!(other)),
    }
}

fn with_session_cookie(status: StatusCode, body: &impl Serialize, cookie: String) -> Response {
    let mut response = (status, Json(body)).into_response();
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().append(SET_COOKIE, value);
    }
    response
}

fn slugify(name: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = true;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-').to_owned();
    if trimmed.is_empty() {
        "org".to_owned()
    } else {
        trimmed.chars().take(48).collect()
    }
}

fn validate_display_name(name: &str) -> ApiResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 100 {
        return Err(ApiError::Validation(
            "display_name must be between 1 and 100 characters".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

/// Register a new user, create their first organization and sign them in.
pub async fn register(
    State(state): State<AppState>,
    Json(payload): Json<RegisterRequest>,
) -> ApiResult<Response> {
    let email = normalize_email(&payload.email);
    if !is_valid_email(&email) {
        return Err(ApiError::Validation("invalid email address".to_owned()));
    }
    let display_name = validate_display_name(&payload.display_name)?;
    let organization_name = payload.organization_name.trim();
    if organization_name.is_empty() || organization_name.len() > 100 {
        return Err(ApiError::Validation(
            "organization_name must be between 1 and 100 characters".to_owned(),
        ));
    }

    let password_hash = hash_password(&payload.password).map_err(auth_error_to_api)?;

    let existing = user::Entity::find()
        .filter(user::Column::Email.eq(&email))
        .one(&state.db)
        .await?;
    if existing.is_some() {
        return Err(ApiError::Conflict("email already registered".to_owned()));
    }

    let now = Utc::now().fixed_offset();
    let org_id = Uuid::new_v4();
    let user_id = Uuid::new_v4();

    let txn = state.db.begin().await?;

    // Ensure unique organization slug.
    let base_slug = slugify(organization_name);
    let mut slug = base_slug.clone();
    if organization::Entity::find()
        .filter(organization::Column::Slug.eq(&slug))
        .one(&txn)
        .await?
        .is_some()
    {
        let suffix = &Uuid::new_v4().simple().to_string()[..8];
        slug = format!("{base_slug}-{suffix}");
    }

    organization::ActiveModel {
        id: Set(org_id),
        name: Set(organization_name.to_owned()),
        slug: Set(slug.clone()),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&txn)
    .await?;

    user::ActiveModel {
        id: Set(user_id),
        email: Set(email.clone()),
        password_hash: Set(Some(password_hash)),
        display_name: Set(display_name.clone()),
        is_active: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&txn)
    .await?;

    membership::ActiveModel {
        id: Set(Uuid::new_v4()),
        organization_id: Set(org_id),
        user_id: Set(user_id),
        role: Set(Role::Owner.as_str().to_owned()),
        created_at: Set(now),
    }
    .insert(&txn)
    .await?;

    let token = create_session(&txn, user_id, state.config.session_ttl_days, None, None).await?;

    audit(
        &txn,
        Some(org_id),
        Some(user_id),
        "auth.register",
        Some(user_id.to_string()),
        json!({ "email": email }),
    )
    .await;

    txn.commit().await?;

    let cookie = build_session_cookie(
        &token,
        state.config.session_ttl_days * 86_400,
        state.config.cookie_secure,
    );

    let body = json!({
        "user": {
            "id": user_id,
            "email": email,
            "display_name": display_name,
        },
        "organization": {
            "id": org_id,
            "name": organization_name,
            "slug": slug,
            "role": Role::Owner.as_str(),
        }
    });

    Ok(with_session_cookie(StatusCode::CREATED, &body, cookie))
}

pub async fn login(
    State(state): State<AppState>,
    Json(payload): Json<LoginRequest>,
) -> ApiResult<Response> {
    let email = normalize_email(&payload.email);

    let user = user::Entity::find()
        .filter(user::Column::Email.eq(&email))
        .one(&state.db)
        .await?;

    // Compare against a dummy hash when the user does not exist to keep
    // response timing roughly constant (basic username enumeration hygiene).
    let Some(user) = user else {
        let _ = verify_password(
            &payload.password,
            "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$7hV6d0m7b6y1s5oM3xWp3H4p0f7oQ8sG6bKX9m2vJ0Y",
        );
        return Err(ApiError::Unauthorized);
    };

    let Some(stored_hash) = user.password_hash.as_deref() else {
        return Err(ApiError::Unauthorized);
    };

    if verify_password(&payload.password, stored_hash).is_err() {
        return Err(ApiError::Unauthorized);
    }
    if !user.is_active {
        return Err(ApiError::Unauthorized);
    }

    let token = create_session(
        &state.db,
        user.id,
        state.config.session_ttl_days,
        None,
        None,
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

    Ok(with_session_cookie(
        StatusCode::OK,
        &json!({ "user": UserResponse::from(&user) }),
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
struct MembershipResponse {
    organization_id: Uuid,
    organization_name: String,
    organization_slug: String,
    role: String,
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
        if let Some(org) = organization::Entity::find_by_id(membership.organization_id)
            .one(&state.db)
            .await?
        {
            items.push(MembershipResponse {
                organization_id: org.id,
                organization_name: org.name,
                organization_slug: org.slug,
                role: membership.role,
            });
        }
    }

    Ok(Json(json!({
        "user": UserResponse::from(&auth_session.user),
        "memberships": items,
    })))
}
