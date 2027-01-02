use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use managez_db::user;
use sea_orm::{ActiveModelTrait, EntityTrait};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::authz::audit;
use crate::config_auth::{
    CONFIG_OTP_TTL_SECS, ConfigAuth, build_config_cookie, clear_config_cookie, destroy_config_otp,
    extract_config_token, touch_config_otp,
};
use crate::error::{ApiError, ApiResult};
use crate::mail;
use crate::routes::server_update::{
    TriggerServerUpdateRequest, server_update_status, start_server_update,
};
use crate::settings::{SettingsUpdate, load_settings, save_settings};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct ConfigLoginRequest {
    pub otp: String,
}

pub async fn login(
    State(state): State<AppState>,
    Json(payload): Json<ConfigLoginRequest>,
) -> ApiResult<Response> {
    let otp = payload.otp.trim();
    if otp.is_empty() {
        return Err(ApiError::Unauthorized);
    }
    let (expires_at, valid) = touch_config_otp(&state.db, otp, true).await?;
    if !valid {
        return Err(ApiError::Unauthorized);
    }
    let cookie = build_config_cookie(otp, state.config.cookie_secure);
    let body = json!({ "authenticated": true, "expires_at": expires_at });
    Ok((
        StatusCode::OK,
        [(axum::http::header::SET_COOKIE, cookie)],
        Json(body),
    )
        .into_response())
}

pub async fn logout(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Response> {
    if let Some(token) = extract_config_token(&headers) {
        destroy_config_otp(&state.db, &token).await?;
    }
    let cookie = clear_config_cookie(state.config.cookie_secure);
    Ok((
        StatusCode::OK,
        [(axum::http::header::SET_COOKIE, cookie)],
        Json(json!({ "ok": true })),
    )
        .into_response())
}

/// Returns whether the current cookie has a valid config OTP. Any request with
/// the config cookie resets the five-minute inactivity timer.
pub async fn session(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<Value>> {
    let Some(token) = extract_config_token(&headers) else {
        return Ok(Json(json!({ "authenticated": false })));
    };
    let (expires_at, valid) = touch_config_otp(&state.db, &token, true).await?;
    if valid {
        Ok(Json(json!({
            "authenticated": true,
            "expires_at": expires_at,
            "ttl_seconds": CONFIG_OTP_TTL_SECS,
        })))
    } else {
        Ok(Json(json!({ "authenticated": false })))
    }
}

pub async fn get_public_settings(
    State(state): State<AppState>,
) -> ApiResult<Json<crate::settings::PublicSettings>> {
    Ok(Json(load_settings(&state.db).await?.public()))
}

pub async fn get_config(
    State(state): State<AppState>,
    _config_auth: ConfigAuth,
) -> ApiResult<Json<Value>> {
    let settings = load_settings(&state.db).await?;
    let app_url = mail::app_base_url(&state.config, &settings);
    Ok(Json(json!({
        "settings": settings.public(),
        "current_version": managez_core::BUILD_VERSION,
        "app_url": app_url,
    })))
}

pub async fn update_config(
    State(state): State<AppState>,
    _config_auth: ConfigAuth,
    Json(update): Json<SettingsUpdate>,
) -> ApiResult<Response> {
    let mut settings = load_settings(&state.db).await?;
    let was_verification_required = settings.require_email_verification;
    settings.apply_update(update)?;
    save_settings(&state.db, &settings).await?;

    if !was_verification_required && settings.require_email_verification {
        // Existing accounts predate the requirement; mark them verified so they
        // are not locked out. New registrations must verify their address.
        let now = Utc::now().fixed_offset();
        let all_users = user::Entity::find().all(&state.db).await?;
        for model in all_users {
            if model.email_verified_at.is_none() {
                let mut active: user::ActiveModel = model.into();
                active.email_verified_at = sea_orm::ActiveValue::Set(Some(now));
                active.update(&state.db).await?;
            }
        }
    }

    audit(
        &state.db,
        None,
        None,
        "config.update",
        Some("general".to_owned()),
        json!({
            "allow_registration": settings.allow_registration,
            "require_email_verification": settings.require_email_verification,
            "guest_access_enabled": settings.guest_access_enabled,
            "mail_enabled": settings.mail.enabled,
        }),
    )
    .await;

    Ok((
        StatusCode::OK,
        Json(json!({
            "settings": settings.public(),
            "app_url": mail::app_base_url(&state.config, &settings),
        })),
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct TestMailRequest {
    pub to: String,
}

pub async fn test_mail(
    State(state): State<AppState>,
    _config_auth: ConfigAuth,
    Json(payload): Json<TestMailRequest>,
) -> ApiResult<Json<Value>> {
    let settings = load_settings(&state.db).await?;
    let to = payload.to.trim();
    if to.is_empty() || !to.contains('@') {
        return Err(ApiError::Validation(
            "a valid recipient email is required".to_owned(),
        ));
    }
    let base_url = mail::app_base_url(&state.config, &settings);
    let email = managez_email::test_email(&base_url)
        .map_err(|err| ApiError::Validation(format!("failed to render test email: {err}")))?;
    mail::send_mail(&state.config, &settings, to, &email)
        .await
        .map_err(ApiError::Validation)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn get_update(
    State(state): State<AppState>,
    _config_auth: ConfigAuth,
) -> ApiResult<Json<crate::routes::server_update::ServerUpdateStatus>> {
    Ok(Json(server_update_status(&state).await?))
}

pub async fn trigger_update(
    State(state): State<AppState>,
    _config_auth: ConfigAuth,
    Json(payload): Json<TriggerServerUpdateRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    start_server_update(&state, &payload.tag).await
}
