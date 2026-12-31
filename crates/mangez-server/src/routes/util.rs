use axum::http::HeaderMap;
use md5::{Digest, Md5};

use crate::error::{ApiError, ApiResult};

/// Deterministic Gravatar identicon URL for a seed string.
pub fn identicon_url(seed: &str) -> String {
    let digest = Md5::digest(seed.as_bytes());
    let hash = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("https://www.gravatar.com/avatar/{hash}?d=identicon&s=160")
}

/// Stable public URL for an entity avatar.
pub fn avatar_url(kind: &str, owner_id: i64) -> String {
    format!("/api/avatars/{kind}/{owner_id}")
}

/// Versioned avatar URL used to bypass cached images after an update.
pub fn avatar_url_version(kind: &str, owner_id: i64, version: i64) -> String {
    format!("/api/avatars/{kind}/{owner_id}?v={version}")
}

/// Generated default icon for a project, stable across renames.
pub fn project_icon_url(project_id: i64) -> String {
    avatar_url("project", project_id)
}

pub fn slugify(name: &str, fallback: &str) -> String {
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
        fallback.to_owned()
    } else {
        trimmed.chars().take(48).collect()
    }
}

pub fn validate_display_name(name: &str) -> ApiResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 100 {
        return Err(ApiError::Validation(
            "display_name must be between 1 and 100 characters".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

pub fn validate_project_name(name: &str) -> ApiResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 100 {
        return Err(ApiError::Validation(
            "name must be between 1 and 100 characters".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

/// Best-effort client metadata for display in the sessions list.
pub fn client_meta(headers: &HeaderMap) -> (Option<String>, Option<String>) {
    let ip = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .filter(|v| !v.is_empty() && v.len() <= 64)
        .map(str::to_owned)
        .or_else(|| {
            headers
                .get("x-real-ip")
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|v| !v.is_empty() && v.len() <= 64)
                .map(str::to_owned)
        });
    let user_agent = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.chars().take(512).collect::<String>());
    (ip, user_agent)
}
