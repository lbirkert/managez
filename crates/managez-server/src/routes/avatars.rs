use crate::security::auth::{generate_opaque_token, normalize_email};
use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use base64::Engine as _;
use chrono::Utc;
use managez_core::{Permission, next_id};
use managez_db::{agent, agent_resource, avatar, project, user};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::AuthSession;
use crate::authz::require_permission;
use crate::error::{ApiError, ApiResult};
use crate::routes::util::{avatar_url_version, identicon_url};
use crate::state::AppState;

const MAX_AVATAR_BYTES: usize = 1_500_000;
const ALLOWED_MIMES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];

fn kind_name(kind: &str) -> ApiResult<&'static str> {
    match kind {
        "user" => Ok("user"),
        "project" => Ok("project"),
        "agent" => Ok("agent"),
        "resource" => Ok("resource"),
        _ => Err(ApiError::NotFound),
    }
}

async fn authorize_owner(
    state: &AppState,
    auth_session: &AuthSession,
    kind: &str,
    owner_id: i64,
) -> ApiResult<()> {
    match kind_name(kind)? {
        "user" => {
            if auth_session.user.id != owner_id || auth_session.user.is_guest {
                return Err(ApiError::Forbidden);
            }
            Ok(())
        }
        "project" => {
            require_permission(
                &state.db,
                owner_id,
                auth_session.user.id,
                Permission::ProjectManage,
            )
            .await?;
            Ok(())
        }
        "agent" => {
            let agent = agent::Entity::find_by_id(owner_id)
                .one(&state.db)
                .await?
                .ok_or(ApiError::NotFound)?;
            require_permission(
                &state.db,
                agent.project_id,
                auth_session.user.id,
                Permission::AgentsManage,
            )
            .await?;
            Ok(())
        }
        "resource" => {
            let resource = agent_resource::Entity::find_by_id(owner_id)
                .one(&state.db)
                .await?
                .ok_or(ApiError::NotFound)?;
            let agent = agent::Entity::find_by_id(resource.agent_id)
                .one(&state.db)
                .await?
                .ok_or(ApiError::NotFound)?;
            require_permission(
                &state.db,
                agent.project_id,
                auth_session.user.id,
                Permission::AgentsManage,
            )
            .await?;
            Ok(())
        }
        _ => Err(ApiError::NotFound),
    }
}

async fn default_seed(state: &AppState, kind: &str, owner_id: i64) -> ApiResult<String> {
    match kind_name(kind)? {
        "user" => {
            let user = user::Entity::find_by_id(owner_id)
                .one(&state.db)
                .await?
                .ok_or(ApiError::NotFound)?;
            Ok(normalize_email(&user.email))
        }
        "project" => {
            project::Entity::find_by_id(owner_id)
                .one(&state.db)
                .await?
                .ok_or(ApiError::NotFound)?;
            Ok(format!("managez-project:{owner_id}"))
        }
        "agent" => {
            agent::Entity::find_by_id(owner_id)
                .one(&state.db)
                .await?
                .ok_or(ApiError::NotFound)?;
            Ok(format!("managez-agent:{owner_id}"))
        }
        "resource" => {
            agent_resource::Entity::find_by_id(owner_id)
                .one(&state.db)
                .await?
                .ok_or(ApiError::NotFound)?;
            Ok(format!("managez-resource:{owner_id}"))
        }
        _ => Err(ApiError::NotFound),
    }
}

fn validate_mime(mime: &str) -> ApiResult<String> {
    let normalized = mime.trim().to_ascii_lowercase();
    if ALLOWED_MIMES.contains(&normalized.as_str()) {
        Ok(normalized)
    } else {
        Err(ApiError::Validation(
            "avatar must be a PNG, JPEG, WebP, or GIF image".to_owned(),
        ))
    }
}

async fn store_avatar(
    state: &AppState,
    kind: &str,
    owner_id: i64,
    seed: Option<String>,
    data: Option<Vec<u8>>,
    mime: Option<String>,
) -> ApiResult<String> {
    let now = Utc::now().fixed_offset();
    let existing = avatar::Entity::find()
        .filter(avatar::Column::Kind.eq(kind))
        .filter(avatar::Column::OwnerId.eq(owner_id))
        .one(&state.db)
        .await?;

    let updated = if let Some(existing) = existing {
        let mut active: avatar::ActiveModel = existing.into();
        if let Some(seed) = seed {
            active.seed = Set(seed);
        }
        active.data = Set(data);
        active.mime = Set(mime);
        active.updated_at = Set(now);
        active.update(&state.db).await?
    } else {
        let seed = seed.unwrap_or_else(|| format!("{kind}:{owner_id}:{}", generate_opaque_token()));
        avatar::ActiveModel {
            id: Set(next_id()),
            kind: Set(kind.to_owned()),
            owner_id: Set(owner_id),
            seed: Set(seed),
            data: Set(data),
            mime: Set(mime),
            updated_at: Set(now),
        }
        .insert(&state.db)
        .await?
    };

    Ok(avatar_url_version(
        kind,
        owner_id,
        updated.updated_at.timestamp_millis(),
    ))
}

pub async fn get_avatar(
    State(state): State<AppState>,
    Path((kind, owner_id)): Path<(String, i64)>,
) -> ApiResult<Response> {
    let kind = kind_name(&kind)?;
    let existing = avatar::Entity::find()
        .filter(avatar::Column::Kind.eq(kind))
        .filter(avatar::Column::OwnerId.eq(owner_id))
        .one(&state.db)
        .await?;

    if let Some(avatar) = existing.as_ref() {
        if let Some(data) = avatar.data.as_ref() {
            let mime = avatar
                .mime
                .as_deref()
                .filter(|mime| ALLOWED_MIMES.contains(mime))
                .unwrap_or("application/octet-stream");
            let mut response = Response::new(Body::from(data.clone()));
            *response.status_mut() = StatusCode::OK;
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            );
            if let Ok(value) = HeaderValue::from_str(mime) {
                response.headers_mut().insert(header::CONTENT_TYPE, value);
            }
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response.headers_mut().insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            return Ok(response);
        }
    }

    let seed = match existing.as_ref() {
        Some(avatar) => avatar.seed.clone(),
        None => default_seed(&state, kind, owner_id).await?,
    };
    let location = identicon_url(&seed);
    let location =
        HeaderValue::from_str(&location).map_err(|err| ApiError::Internal(anyhow::anyhow!(err)))?;
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::FOUND;
    response.headers_mut().insert(header::LOCATION, location);
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

#[derive(Debug, Deserialize)]
pub struct UploadAvatarRequest {
    pub data: String,
    #[serde(default)]
    pub mime: Option<String>,
}

pub async fn upload_avatar(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((kind, owner_id)): Path<(String, i64)>,
    Json(payload): Json<UploadAvatarRequest>,
) -> ApiResult<Json<Value>> {
    let kind = kind_name(&kind)?;
    authorize_owner(&state, &auth_session, kind, owner_id).await?;

    let raw = payload.data.trim();
    let (mime_hint, encoded) = if let Some(rest) = raw.strip_prefix("data:") {
        let (meta, data) = rest
            .split_once(',')
            .ok_or_else(|| ApiError::Validation("invalid image data URL".to_owned()))?;
        let mime = meta.split(';').next().unwrap_or("").to_owned();
        (Some(mime), data)
    } else {
        (None, raw)
    };
    let mime = validate_mime(
        payload
            .mime
            .as_deref()
            .or(mime_hint.as_deref())
            .unwrap_or("image/png"),
    )?;

    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(encoded))
        .map_err(|_| ApiError::Validation("invalid image data".to_owned()))?;
    if decoded.is_empty() {
        return Err(ApiError::Validation("avatar image is empty".to_owned()));
    }
    if decoded.len() > MAX_AVATAR_BYTES {
        return Err(ApiError::Validation(
            "avatar image must be smaller than 1.5 MB".to_owned(),
        ));
    }

    let url = store_avatar(&state, kind, owner_id, None, Some(decoded), Some(mime)).await?;
    Ok(Json(json!({ "avatar_url": url })))
}

pub async fn regenerate_avatar(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((kind, owner_id)): Path<(String, i64)>,
) -> ApiResult<Json<Value>> {
    let kind = kind_name(&kind)?;
    authorize_owner(&state, &auth_session, kind, owner_id).await?;
    let seed = format!("{kind}:{owner_id}:{}", generate_opaque_token());
    let url = store_avatar(&state, kind, owner_id, Some(seed), None, None).await?;
    Ok(Json(json!({ "avatar_url": url })))
}

pub async fn delete_avatar(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((kind, owner_id)): Path<(String, i64)>,
) -> ApiResult<Json<Value>> {
    let kind = kind_name(&kind)?;
    authorize_owner(&state, &auth_session, kind, owner_id).await?;
    avatar::Entity::delete_many()
        .filter(avatar::Column::Kind.eq(kind))
        .filter(avatar::Column::OwnerId.eq(owner_id))
        .exec(&state.db)
        .await?;
    let url = avatar_url_version(kind, owner_id, Utc::now().timestamp_millis());
    Ok(Json(json!({ "avatar_url": url })))
}

/// Remove the stored avatar row when an agent is deleted.
pub async fn remove_owner_avatar(
    db: &impl sea_orm::ConnectionTrait,
    kind: &str,
    owner_id: i64,
) -> Result<(), sea_orm::DbErr> {
    avatar::Entity::delete_many()
        .filter(avatar::Column::Kind.eq(kind))
        .filter(avatar::Column::OwnerId.eq(owner_id))
        .exec(db)
        .await?;
    Ok(())
}
