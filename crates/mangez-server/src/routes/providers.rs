use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::Utc;
use mangez_core::{Permission, ProviderKind};
use mangez_db::provider_connection;
use mangez_providers::build_provider;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth::AuthSession;
use crate::authz::{audit, require_permission};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

#[derive(Debug, Serialize)]
struct ProviderResponse {
    id: Uuid,
    organization_id: Uuid,
    name: String,
    kind: String,
    config: Value,
    created_by: Option<Uuid>,
    created_at: chrono::DateTime<chrono::FixedOffset>,
    updated_at: chrono::DateTime<chrono::FixedOffset>,
}

impl From<&provider_connection::Model> for ProviderResponse {
    fn from(p: &provider_connection::Model) -> Self {
        Self {
            id: p.id,
            organization_id: p.organization_id,
            name: p.name.clone(),
            kind: p.kind.clone(),
            config: p.config.clone(),
            created_by: p.created_by,
            created_at: p.created_at,
            updated_at: p.updated_at,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct CreateProviderRequest {
    pub name: String,
    pub kind: String,
    #[serde(default = "default_config")]
    pub config: Value,
}

fn default_config() -> Value {
    json!({})
}

#[derive(Debug, Deserialize)]
pub struct UpdateProviderRequest {
    pub name: Option<String>,
    pub config: Option<Value>,
}

fn validate_name(name: &str) -> ApiResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 100 {
        return Err(ApiError::Validation(
            "provider name must be between 1 and 100 characters".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

fn parse_kind(kind: &str) -> ApiResult<ProviderKind> {
    kind.parse::<ProviderKind>()
        .map_err(|_| ApiError::Validation(format!("unknown provider kind: {kind}")))
}

pub async fn list_providers(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(organization_id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        organization_id,
        auth_session.user.id,
        Permission::ProvidersRead,
    )
    .await?;

    let providers = provider_connection::Entity::find()
        .filter(provider_connection::Column::OrganizationId.eq(organization_id))
        .all(&state.db)
        .await?;

    let items: Vec<ProviderResponse> = providers.iter().map(ProviderResponse::from).collect();
    Ok(Json(json!({ "providers": items })))
}

pub async fn create_provider(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(organization_id): Path<Uuid>,
    Json(payload): Json<CreateProviderRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    require_permission(
        &state.db,
        organization_id,
        auth_session.user.id,
        Permission::ProvidersWrite,
    )
    .await?;

    let name = validate_name(&payload.name)?;
    let kind = parse_kind(&payload.kind)?;

    // Validate config shape eagerly so bad connections fail at creation time.
    build_provider(kind, &payload.config)
        .map_err(|e| ApiError::Validation(format!("invalid provider config: {e}")))?;

    let duplicate = provider_connection::Entity::find()
        .filter(provider_connection::Column::OrganizationId.eq(organization_id))
        .filter(provider_connection::Column::Name.eq(&name))
        .one(&state.db)
        .await?;
    if duplicate.is_some() {
        return Err(ApiError::Conflict(
            "a provider with this name already exists in the organization".to_owned(),
        ));
    }

    let now = Utc::now().fixed_offset();
    let provider = provider_connection::ActiveModel {
        id: Set(Uuid::new_v4()),
        organization_id: Set(organization_id),
        name: Set(name.clone()),
        kind: Set(kind.as_str().to_owned()),
        config: Set(payload.config.clone()),
        credentials_encrypted: Set(None),
        created_by: Set(Some(auth_session.user.id)),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await?;

    audit(
        &state.db,
        Some(organization_id),
        Some(auth_session.user.id),
        "provider.create",
        Some(provider.id.to_string()),
        json!({ "name": name, "kind": kind.as_str() }),
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(json!({ "provider": ProviderResponse::from(&provider) })),
    ))
}

pub async fn get_provider(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((organization_id, provider_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        organization_id,
        auth_session.user.id,
        Permission::ProvidersRead,
    )
    .await?;

    let provider = provider_connection::Entity::find()
        .filter(provider_connection::Column::Id.eq(provider_id))
        .filter(provider_connection::Column::OrganizationId.eq(organization_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    Ok(Json(
        json!({ "provider": ProviderResponse::from(&provider) }),
    ))
}

pub async fn update_provider(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((organization_id, provider_id)): Path<(Uuid, Uuid)>,
    Json(payload): Json<UpdateProviderRequest>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        organization_id,
        auth_session.user.id,
        Permission::ProvidersWrite,
    )
    .await?;

    let provider = provider_connection::Entity::find()
        .filter(provider_connection::Column::Id.eq(provider_id))
        .filter(provider_connection::Column::OrganizationId.eq(organization_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    let kind: ProviderKind = provider
        .kind
        .parse()
        .map_err(|_| ApiError::Internal(anyhow::anyhow!("invalid provider kind stored")))?;

    let new_name = match payload.name {
        Some(name) => Some(validate_name(&name)?),
        None => None,
    };
    let new_config = match payload.config {
        Some(config) => {
            build_provider(kind, &config)
                .map_err(|e| ApiError::Validation(format!("invalid provider config: {e}")))?;
            Some(config)
        }
        None => None,
    };

    let mut active: provider_connection::ActiveModel = provider.into();
    if let Some(name) = new_name {
        active.name = Set(name);
    }
    if let Some(config) = new_config {
        active.config = Set(config);
    }
    active.updated_at = Set(Utc::now().fixed_offset());
    let updated = active.update(&state.db).await?;

    audit(
        &state.db,
        Some(organization_id),
        Some(auth_session.user.id),
        "provider.update",
        Some(updated.id.to_string()),
        json!({}),
    )
    .await;

    Ok(Json(
        json!({ "provider": ProviderResponse::from(&updated) }),
    ))
}

pub async fn delete_provider(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((organization_id, provider_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    require_permission(
        &state.db,
        organization_id,
        auth_session.user.id,
        Permission::ProvidersWrite,
    )
    .await?;

    let result = provider_connection::Entity::delete_many()
        .filter(provider_connection::Column::Id.eq(provider_id))
        .filter(provider_connection::Column::OrganizationId.eq(organization_id))
        .exec(&state.db)
        .await?;

    if result.rows_affected == 0 {
        return Err(ApiError::NotFound);
    }

    audit(
        &state.db,
        Some(organization_id),
        Some(auth_session.user.id),
        "provider.delete",
        Some(provider_id.to_string()),
        json!({}),
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

/// List resources for a stored provider. Provides the wiring between API and
/// provider adapters; concrete provider calls arrive in the next milestone.
pub async fn list_resources(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((organization_id, provider_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        organization_id,
        auth_session.user.id,
        Permission::ResourcesRead,
    )
    .await?;

    let provider_row = provider_connection::Entity::find()
        .filter(provider_connection::Column::Id.eq(provider_id))
        .filter(provider_connection::Column::OrganizationId.eq(organization_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    let kind: ProviderKind = provider_row
        .kind
        .parse()
        .map_err(|_| ApiError::Internal(anyhow::anyhow!("invalid provider kind stored")))?;
    let provider = build_provider(kind, &provider_row.config)?;
    let resources = provider.list_resources().await?;

    Ok(Json(json!({
        "resources": resources,
        "capabilities": provider.capabilities(),
    })))
}
