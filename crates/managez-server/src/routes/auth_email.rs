use crate::security::auth::{
    generate_opaque_token, hash_opaque_token, hash_password, normalize_email,
};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use chrono::{Duration as ChronoDuration, Utc};
use managez_core::next_id;
use managez_db::{auth_token, user};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set, TransactionTrait};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::authz::audit;
use crate::error::{ApiError, ApiResult};
use crate::mail;
use crate::routes::auth::{UserResponse, auth_error_to_api, with_session_cookie};
use crate::routes::util::client_meta;
use crate::session::{build_session_cookie, create_session};
use crate::settings::load_settings;
use crate::state::AppState;

pub const PURPOSE_VERIFY_EMAIL: &str = "verify_email";
pub const PURPOSE_PASSWORD_RESET: &str = "password_reset";
const VERIFY_TTL_MINUTES: i64 = 24 * 60;
const RESET_TTL_MINUTES: i64 = 60;

pub async fn create_auth_token(
    db: &impl sea_orm::ConnectionTrait,
    user_id: i64,
    purpose: &str,
    ttl_minutes: i64,
) -> ApiResult<String> {
    auth_token::Entity::delete_many()
        .filter(auth_token::Column::UserId.eq(user_id))
        .filter(auth_token::Column::Purpose.eq(purpose))
        .exec(db)
        .await?;
    let raw = generate_opaque_token();
    let now = Utc::now();
    let row = auth_token::ActiveModel {
        id: Set(next_id()),
        user_id: Set(user_id),
        purpose: Set(purpose.to_owned()),
        token_hash: Set(hash_opaque_token(&raw)),
        expires_at: Set((now + ChronoDuration::minutes(ttl_minutes)).fixed_offset()),
        used_at: Set(None),
        created_at: Set(now.fixed_offset()),
    };
    row.insert(db).await?;
    Ok(raw)
}

pub async fn send_verification_mail(state: &AppState, user: &user::Model) -> Result<(), String> {
    let settings = load_settings(&state.db)
        .await
        .map_err(|e| format!("load settings: {e:?}"))?;
    let token = create_auth_token(&state.db, user.id, PURPOSE_VERIFY_EMAIL, VERIFY_TTL_MINUTES)
        .await
        .map_err(|e| format!("create token: {e:?}"))?;
    let base = mail::app_base_url(&state.config, &settings);
    let email = managez_email::verify_email(managez_email::VerifyEmail {
        base_url: &base,
        token: &token,
        display_name: &user.display_name,
    })
    .map_err(|err| format!("render verification email: {err}"))?;
    mail::send_mail(&state.config, &settings, &user.email, &email).await
}

pub async fn email_verification_required(state: &AppState, user: &user::Model) -> ApiResult<bool> {
    let settings = load_settings(&state.db).await?;
    Ok(settings.require_email_verification && user.email_verified_at.is_none())
}

/// Rejects sign-in for unverified accounts when verification is required.
pub async fn ensure_email_verified(state: &AppState, user: &user::Model) -> ApiResult<()> {
    if email_verification_required(state, user).await? {
        return Err(ApiError::ForbiddenDetail(
            "please verify your email address before signing in".to_owned(),
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct VerifyEmailRequest {
    pub token: String,
}

pub async fn verify_email(
    State(state): State<AppState>,
    Json(payload): Json<VerifyEmailRequest>,
) -> ApiResult<Json<Value>> {
    let token_hash = hash_opaque_token(payload.token.trim());
    let now = Utc::now().fixed_offset();
    let row = auth_token::Entity::find()
        .filter(auth_token::Column::TokenHash.eq(token_hash))
        .filter(auth_token::Column::Purpose.eq(PURPOSE_VERIFY_EMAIL))
        .one(&state.db)
        .await?
        .ok_or_else(|| ApiError::Validation("invalid or expired verification link".to_owned()))?;
    if row.used_at.is_some() || row.expires_at <= now {
        return Err(ApiError::Validation(
            "invalid or expired verification link".to_owned(),
        ));
    }
    let user = user::Entity::find_by_id(row.user_id)
        .one(&state.db)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if !user.is_active {
        return Err(ApiError::Unauthorized);
    }

    let txn = state.db.begin().await?;
    if user.email_verified_at.is_none() {
        let mut active: user::ActiveModel = user.clone().into();
        active.email_verified_at = Set(Some(now));
        active.updated_at = Set(now);
        active.update(&txn).await?;
    }
    let mut token_active: auth_token::ActiveModel = row.into();
    token_active.used_at = Set(Some(now));
    token_active.update(&txn).await?;
    audit(
        &txn,
        None,
        Some(user.id),
        "auth.email_verified",
        Some(user.id.to_string()),
        json!({}),
    )
    .await;
    txn.commit().await?;

    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ResendVerificationRequest {
    pub email: String,
}

pub async fn resend_verification(
    State(state): State<AppState>,
    Json(payload): Json<ResendVerificationRequest>,
) -> ApiResult<Json<Value>> {
    let email = normalize_email(&payload.email);
    let settings = load_settings(&state.db).await?;
    if !settings.mail.enabled {
        return Err(ApiError::Validation("mail is not configured".to_owned()));
    }
    if let Some(user) = user::Entity::find()
        .filter(user::Column::Email.eq(&email))
        .one(&state.db)
        .await?
    {
        if user.is_active && user.email_verified_at.is_none() {
            if let Err(err) = send_verification_mail(&state, &user).await {
                tracing::error!(error = %err, user_id = user.id, "failed to send verification mail");
            }
        }
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ForgotPasswordRequest {
    pub email: String,
}

pub async fn forgot_password(
    State(state): State<AppState>,
    Json(payload): Json<ForgotPasswordRequest>,
) -> ApiResult<Json<Value>> {
    let email = normalize_email(&payload.email);
    let settings = load_settings(&state.db).await?;
    if !settings.mail.enabled {
        return Err(ApiError::Validation("mail is not configured".to_owned()));
    }
    if let Some(user) = user::Entity::find()
        .filter(user::Column::Email.eq(&email))
        .one(&state.db)
        .await?
    {
        if user.is_active {
            let token = create_auth_token(
                &state.db,
                user.id,
                PURPOSE_PASSWORD_RESET,
                RESET_TTL_MINUTES,
            )
            .await?;
            let base = mail::app_base_url(&state.config, &settings);
            let email = match managez_email::password_reset(managez_email::PasswordResetEmail {
                base_url: &base,
                token: &token,
                display_name: &user.display_name,
            }) {
                Ok(email) => email,
                Err(err) => {
                    tracing::error!(error = %err, user_id = user.id, "failed to render password reset mail");
                    return Ok(Json(json!({ "ok": true })));
                }
            };
            if let Err(err) = mail::send_mail(&state.config, &settings, &user.email, &email).await {
                tracing::error!(error = %err, user_id = user.id, "failed to send password reset mail");
            }
        }
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ResetPasswordRequest {
    pub token: String,
    pub new_password: String,
}

pub async fn reset_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<ResetPasswordRequest>,
) -> ApiResult<Response> {
    let token_hash = hash_opaque_token(payload.token.trim());
    let now = Utc::now().fixed_offset();
    let row = auth_token::Entity::find()
        .filter(auth_token::Column::TokenHash.eq(token_hash))
        .filter(auth_token::Column::Purpose.eq(PURPOSE_PASSWORD_RESET))
        .one(&state.db)
        .await?
        .ok_or_else(|| ApiError::Validation("invalid or expired reset link".to_owned()))?;
    if row.used_at.is_some() || row.expires_at <= now {
        return Err(ApiError::Validation(
            "invalid or expired reset link".to_owned(),
        ));
    }
    let user = user::Entity::find_by_id(row.user_id)
        .one(&state.db)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if !user.is_active {
        return Err(ApiError::Unauthorized);
    }
    let password_hash = hash_password(&payload.new_password).map_err(auth_error_to_api)?;

    let txn = state.db.begin().await?;
    let mut active: user::ActiveModel = user.clone().into();
    active.password_hash = Set(Some(password_hash));
    active.email_verified_at = Set(user.email_verified_at.or(Some(now)));
    active.updated_at = Set(now);
    active.update(&txn).await?;

    managez_db::session::Entity::delete_many()
        .filter(managez_db::session::Column::UserId.eq(user.id))
        .exec(&txn)
        .await?;
    auth_token::Entity::delete_many()
        .filter(auth_token::Column::UserId.eq(user.id))
        .exec(&txn)
        .await?;

    let (ip, user_agent) = client_meta(&headers);
    let token =
        create_session(&txn, user.id, state.config.session_ttl_days, ip, user_agent).await?;
    audit(
        &txn,
        None,
        Some(user.id),
        "auth.password_reset",
        Some(user.id.to_string()),
        json!({}),
    )
    .await;
    txn.commit().await?;

    let updated = user::Entity::find_by_id(user.id)
        .one(&state.db)
        .await?
        .ok_or(ApiError::Internal(anyhow::anyhow!("user disappeared")))?;
    let user_response = UserResponse::load(&state.db, &updated).await?;
    let cookie = build_session_cookie(
        &token,
        state.config.session_ttl_days * 86_400,
        state.config.cookie_secure,
    );
    Ok(with_session_cookie(
        StatusCode::OK,
        &json!({ "user": user_response }),
        cookie,
    ))
}
