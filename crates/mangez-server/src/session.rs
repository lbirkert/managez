use chrono::{Duration, Utc};
use mangez_auth::{generate_session_token, hash_session_token};
use mangez_db::{session, user};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    Set, TransactionTrait,
};
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};

pub const SESSION_COOKIE_NAME: &str = "mangez_session";

/// Create a new session row and return the raw (unhashed) token for the cookie.
pub async fn create_session<C: ConnectionTrait>(
    db: &C,
    user_id: Uuid,
    ttl_days: i64,
    ip_address: Option<String>,
    user_agent: Option<String>,
) -> ApiResult<String> {
    let token = generate_session_token();
    let now = Utc::now();
    let session = session::ActiveModel {
        id: Set(Uuid::new_v4()),
        user_id: Set(user_id),
        token_hash: Set(hash_session_token(&token)),
        expires_at: Set((now + Duration::days(ttl_days)).fixed_offset()),
        created_at: Set(now.fixed_offset()),
        last_used_at: Set(None),
        ip_address: Set(ip_address),
        user_agent: Set(user_agent),
        ..Default::default()
    };
    session.insert(db).await?;
    Ok(token)
}

/// Validate a raw session token and return the session + active user.
pub async fn resolve_session(
    db: &DatabaseConnection,
    raw_token: &str,
) -> ApiResult<(session::Model, user::Model)> {
    let token_hash = hash_session_token(raw_token);
    let session = session::Entity::find()
        .filter(session::Column::TokenHash.eq(token_hash))
        .one(db)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    if session.expires_at <= Utc::now().fixed_offset() {
        return Err(ApiError::Unauthorized);
    }

    let user = user::Entity::find_by_id(session.user_id)
        .one(db)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    if !user.is_active {
        return Err(ApiError::Unauthorized);
    }

    Ok((session, user))
}

pub async fn destroy_session<C: ConnectionTrait>(db: &C, raw_token: &str) -> ApiResult<()> {
    let token_hash = hash_session_token(raw_token);
    session::Entity::delete_many()
        .filter(session::Column::TokenHash.eq(token_hash))
        .exec(db)
        .await?;
    Ok(())
}

pub fn build_session_cookie(token: &str, max_age_secs: i64, secure: bool) -> String {
    let mut cookie = format!(
        "{SESSION_COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}"
    );
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}

pub fn clear_session_cookie(secure: bool) -> String {
    build_session_cookie("", 0, secure)
}

/// Extract a cookie value from a Cookie header (handles multiple pairs).
pub fn parse_cookie(header: &str, name: &str) -> Option<String> {
    header.split(';').find_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        (key == name).then(|| value.to_owned())
    })
}

/// Helper used by register: start a transaction if needed later. Exported so
/// the module stays the single owner of session lifecycle.
pub async fn begin(db: &DatabaseConnection) -> ApiResult<sea_orm::DatabaseTransaction> {
    db.begin().await.map_err(ApiError::from)
}
