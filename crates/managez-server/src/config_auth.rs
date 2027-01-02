use crate::security::auth::hash_opaque_token;
use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::header::COOKIE;
use axum::http::request::Parts;
use chrono::{Duration, Utc};
use managez_db::config_otp;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};

use crate::error::{ApiError, ApiResult};
use crate::session::parse_cookie;
use crate::state::AppState;

pub const CONFIG_COOKIE_NAME: &str = "managez_config_session";
pub const CONFIG_OTP_TTL_SECS: i64 = 300;

/// Authenticated config-dashboard request. Every authenticated request slides
/// the OTP expiry forward by five minutes.
pub struct ConfigAuth;

impl FromRequestParts<AppState> for ConfigAuth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = extract_config_token(&parts.headers).ok_or(ApiError::Unauthorized)?;
        let (_expires_at, touched) = touch_config_otp(&state.db, &token, true).await?;
        if touched {
            Ok(Self)
        } else {
            Err(ApiError::Unauthorized)
        }
    }
}

pub fn extract_config_token(headers: &HeaderMap) -> Option<String> {
    let cookie_header = headers.get(COOKIE)?.to_str().ok()?;
    parse_cookie(cookie_header, CONFIG_COOKIE_NAME)
}

/// Returns `(expires_at, valid)`. When `extend` is set, a valid OTP's expiry is
/// reset to five minutes from now.
pub async fn touch_config_otp(
    db: &sea_orm::DatabaseConnection,
    raw_token: &str,
    extend: bool,
) -> ApiResult<(chrono::DateTime<chrono::FixedOffset>, bool)> {
    let token_hash = hash_opaque_token(raw_token.trim());
    let Some(row) = config_otp::Entity::find()
        .filter(config_otp::Column::TokenHash.eq(token_hash))
        .one(db)
        .await?
    else {
        return Ok((Utc::now().fixed_offset(), false));
    };
    let now = Utc::now();
    if row.expires_at <= now.fixed_offset() {
        let _ = config_otp::Entity::delete_by_id(row.id).exec(db).await;
        return Ok((row.expires_at, false));
    }
    if !extend {
        return Ok((row.expires_at, true));
    }
    let expires_at = (now + Duration::seconds(CONFIG_OTP_TTL_SECS)).fixed_offset();
    let mut active: config_otp::ActiveModel = row.into();
    active.expires_at = Set(expires_at);
    active.update(db).await?;
    Ok((expires_at, true))
}

pub async fn destroy_config_otp(
    db: &sea_orm::DatabaseConnection,
    raw_token: &str,
) -> ApiResult<()> {
    let token_hash = hash_opaque_token(raw_token.trim());
    config_otp::Entity::delete_many()
        .filter(config_otp::Column::TokenHash.eq(token_hash))
        .exec(db)
        .await?;
    Ok(())
}

pub fn build_config_cookie(token: &str, secure: bool) -> String {
    let mut cookie = format!("{CONFIG_COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Strict");
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}

pub fn clear_config_cookie(secure: bool) -> String {
    let mut cookie = format!("{CONFIG_COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0");
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}
