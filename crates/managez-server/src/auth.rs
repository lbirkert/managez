use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::header::COOKIE;
use axum::http::request::Parts;
use managez_db::{session, user};

use crate::error::ApiError;
use crate::session::{SESSION_COOKIE_NAME, parse_cookie, resolve_session};
use crate::state::AppState;

/// Authenticated request context, extracted from the session cookie.
pub struct AuthSession {
    pub user: user::Model,
    pub session: session::Model,
    pub raw_token: String,
}

impl FromRequestParts<AppState> for AuthSession {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = extract_session_token(&parts.headers).ok_or(ApiError::Unauthorized)?;
        let (session, user) = resolve_session(&state.db, &token).await?;
        Ok(Self {
            user,
            session,
            raw_token: token,
        })
    }
}

pub fn extract_session_token(headers: &HeaderMap) -> Option<String> {
    let cookie_header = headers.get(COOKIE)?.to_str().ok()?;
    parse_cookie(cookie_header, SESSION_COOKIE_NAME)
}
