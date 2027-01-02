mod console;
mod docker;
mod files;
mod records;
mod scripts;

pub use console::*;
pub use docker::*;
pub use files::*;
pub use records::*;
pub use scripts::*;

use crate::security::auth::{generate_opaque_token, hash_opaque_token};
use axum::Json;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use chrono::{Duration, Utc};
use futures_util::{SinkExt, StreamExt};
use managez_core::{
    AGENT_PROTOCOL_VERSION, AgentAction, AgentMetrics, AgentToServer,
    DEFAULT_HEARTBEAT_INTERVAL_SECS, EnrollmentRequest, EnrollmentResponse, HostInfo, Permission,
    ResourceAction, ServerToAgent, VirtualizationInfoField, VirtualizationProvider,
    VirtualizationSnapshot, next_id, short_suffix,
};
use managez_db::{agent, agent_metric, agent_resource, agent_resource_metric};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::agent_hub::{DockerResponse, FileResponse, TerminalEvent, VncEvent};
use crate::auth::AuthSession;
use crate::authz::{audit, membership_permissions, require_permission};
use crate::error::{ApiError, ApiResult};
use crate::routes::avatars::remove_owner_avatar;
use crate::routes::util::versioned_avatar_url;
use crate::state::AppState;

fn sanitize_field(raw: &str, fallback: &str, max_len: usize) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max_len)
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        fallback.to_owned()
    } else {
        cleaned.to_owned()
    }
}

fn is_transient_agent(agent: &agent::Model) -> bool {
    agent
        .metadata
        .get("transient")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn is_persistent_machine(agent: &agent::Model) -> bool {
    agent
        .metadata
        .get("persistent")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn clamp_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

const INSTALL_MODES: [&str; 4] = ["system", "user", "transient", "transient-root"];

fn powershell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn build_install_command(
    public_url: Option<&str>,
    api_key: &str,
    target: &str,
    mode: &str,
) -> Option<String> {
    let base = public_url?.trim_end_matches('/');
    let command = if target == "windows" {
        let qbase = powershell_single_quote(base);
        let qkey = powershell_single_quote(api_key);
        let qmode = powershell_single_quote(mode);
        format!(
            "powershell -NoProfile -ExecutionPolicy Bypass -Command \"& ([scriptblock]::Create((Invoke-RestMethod -UseBasicParsing {qbase}/api/agent/install.ps1))) -ApiKey {qkey} -Mode {qmode}\""
        )
    } else {
        let qbase = shell_single_quote(base);
        let qkey = shell_single_quote(api_key);
        let shell = if matches!(mode, "system" | "transient-root") {
            "sudo sh"
        } else {
            "sh"
        };
        format!(
            "curl -fsSL {qbase}/api/agent/install.sh | {shell} -s -- --api-key {qkey} --mode {mode}"
        )
    };
    Some(command)
}

/// Target families shown in the UI. The installer detects the concrete OS and
/// architecture itself, so Linux, macOS and BSD share one Unix option.
const INSTALL_TARGETS: [(&str, &str); 2] = [("unix", "Unix"), ("windows", "Windows")];

/// Binary asset target identifiers accepted by the download/version endpoints.
const AGENT_TARGETS: [(&str, &str); 9] = [
    ("linux-x86_64", "Linux · x86_64"),
    ("linux-aarch64", "Linux · arm64"),
    ("linux-armv7", "Linux · armv7"),
    ("macos-aarch64", "macOS · Apple Silicon"),
    ("macos-x86_64", "macOS · Intel"),
    ("windows-x86_64", "Windows · x86_64"),
    ("windows-aarch64", "Windows · arm64"),
    ("bsd-x86_64", "BSD · x86_64"),
    ("bsd-aarch64", "BSD · arm64"),
];

fn install_target_entries() -> Vec<(&'static str, &'static str, bool)> {
    INSTALL_TARGETS
        .iter()
        .map(|(target, label)| (*target, *label, true))
        .collect()
}

fn machine_install_commands(public_url: Option<&str>, api_key: &str) -> Vec<Value> {
    install_target_entries()
        .iter()
        .map(|(target, label, available)| {
            let commands = serde_json::Map::from_iter(INSTALL_MODES.iter().map(|mode| {
                (
                    (*mode).to_owned(),
                    json!(build_install_command(public_url, api_key, target, mode)),
                )
            }));
            json!({
                "target": target,
                "label": label,
                "available": available,
                "commands": commands,
            })
        })
        .collect()
}

fn machine_install_json(machine_id: i64, api_key: Option<&str>, public_url: Option<&str>) -> Value {
    match api_key {
        Some(api_key) => json!({
            "machine_id": machine_id.to_string(),
            "api_key": api_key,
            "install_command": build_install_command(public_url, api_key, "unix", "system"),
            "install_commands": machine_install_commands(public_url, api_key),
        }),
        None => json!({
            "machine_id": machine_id.to_string(),
            "api_key": Value::Null,
            "install_command": Value::Null,
            "install_commands": [],
        }),
    }
}

fn request_base_url(state: &AppState, headers: &HeaderMap) -> String {
    if let Some(url) = state.config.public_url.as_deref() {
        return url.trim_end_matches('/').to_owned();
    }
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("localhost:8080");
    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| *value == "http" || *value == "https")
        .unwrap_or("http");
    format!("{scheme}://{host}")
}

fn render_server_url(template: &str, base_url: &str, powershell: bool) -> String {
    let escaped = if powershell {
        base_url.replace('\'', "''")
    } else {
        base_url.replace('\'', "'\\''")
    };
    template.replace("{{SERVER_URL}}", &escaped)
}

pub async fn list_agents(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(project_id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let membership = require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::AgentsRead,
    )
    .await?;
    let permissions = membership_permissions(&state.db, &membership).await?;
    let can_read_resources = permissions.contains(&Permission::ResourcesRead);
    let can_view_details = permissions.contains(&Permission::AgentsDetailsRead);
    let can_view_metrics = permissions.contains(&Permission::AgentsMetricsRead);

    let agents = agent::Entity::find()
        .filter(agent::Column::ProjectId.eq(project_id))
        .order_by_asc(agent::Column::CreatedAt)
        .all(&state.db)
        .await?;

    let agent_ids: Vec<i64> = agents.iter().map(|a| a.id).collect();
    let mut online_by_agent: std::collections::HashMap<i64, bool> =
        std::collections::HashMap::new();
    for a in &agents {
        online_by_agent.insert(a.id, state.agent_hub.is_online(&a.id).await);
    }
    let mut resources_by_agent: std::collections::HashMap<i64, Vec<Value>> =
        std::collections::HashMap::new();
    if can_read_resources && !agent_ids.is_empty() {
        let resources = agent_resource::Entity::find()
            .filter(agent_resource::Column::AgentId.is_in(agent_ids))
            .order_by_asc(agent_resource::Column::Name)
            .all(&state.db)
            .await?;
        for resource in resources {
            let parent_online = online_by_agent
                .get(&resource.agent_id)
                .copied()
                .unwrap_or(false);
            resources_by_agent
                .entry(resource.agent_id)
                .or_default()
                .push(
                    resource_json(
                        &state.db,
                        &resource,
                        parent_online,
                        can_view_details,
                        can_view_metrics,
                    )
                    .await?,
                );
        }
    }

    let server_version = managez_core::BUILD_VERSION;
    let mut items = Vec::with_capacity(agents.len());
    for a in agents {
        let providers = stored_providers(&a);
        let online = online_by_agent.get(&a.id).copied().unwrap_or(false);
        let avatar_url = versioned_avatar_url(&state.db, "agent", a.id).await?;
        let resources = resources_by_agent.remove(&a.id).unwrap_or_default();
        let transient = is_transient_agent(&a);
        let update_available = !transient
            && a.agent_version
                .as_deref()
                .is_some_and(|version| version != server_version);
        items.push(json!({
            "id": a.id.to_string(),
            "project_id": a.project_id.to_string(),
            "name": a.name,
            "avatar_url": avatar_url,
            "hostname": if can_view_details { json!(a.hostname) } else { Value::Null },
            "os": if can_view_details { json!(a.os) } else { Value::Null },
            "arch": if can_view_details { json!(a.arch) } else { Value::Null },
            "agent_version": if can_view_details { json!(a.agent_version) } else { Value::Null },
            "updating_version": a.updating_version,
            "transient": transient,
            "update_available": update_available,
            "provider_kind": a.provider_kind,
            "provider_version": if can_view_details { json!(a.provider_version) } else { Value::Null },
            "provider_info": if can_view_details { json!(a.provider_info) } else { Value::Null },
            "providers": if can_view_details { json!(providers) } else { Value::Null },
            "host_info": if can_view_details { json!(a.host_info) } else { Value::Null },
            "resources": resources,
            "status": if online { "online" } else { "offline" },
            "online": online,
            "last_seen_at": if can_view_details { json!(a.last_seen_at) } else { Value::Null },
            "uptime_seconds": if can_view_metrics { json!(a.uptime_seconds) } else { Value::Null },
            "cpu_percent": if can_view_metrics { json!(a.cpu_percent) } else { Value::Null },
            "memory_used_bytes": if can_view_metrics { json!(a.memory_used_bytes) } else { Value::Null },
            "memory_total_bytes": if can_view_metrics { json!(a.memory_total_bytes) } else { Value::Null },
            "disk_used_bytes": if can_view_metrics { json!(a.disk_used_bytes) } else { Value::Null },
            "disk_total_bytes": if can_view_metrics { json!(a.disk_total_bytes) } else { Value::Null },
            "created_at": if can_view_details { json!(a.created_at) } else { Value::Null },
            "updated_at": if can_view_details { json!(a.updated_at) } else { Value::Null },
        }));
    }

    Ok(Json(json!({
        "agents": items,
        "server_version": server_version,
    })))
}

#[derive(Debug, Deserialize)]
pub struct CreateMachineRequest {
    #[serde(default)]
    pub name: Option<String>,
}

pub async fn create_machine(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path(project_id): Path<i64>,
    Json(payload): Json<CreateMachineRequest>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::AgentsManage,
    )
    .await?;

    let base_name = payload
        .name
        .as_deref()
        .map(|name| sanitize_field(name, "New machine", 64))
        .unwrap_or_else(|| "New machine".to_owned());
    if base_name.trim().is_empty() {
        return Err(ApiError::Validation(
            "machine name must not be empty".to_owned(),
        ));
    }

    let mut name = base_name.clone();
    let mut attempts = 0;
    loop {
        let existing = agent::Entity::find()
            .filter(agent::Column::ProjectId.eq(project_id))
            .filter(agent::Column::Name.eq(&name))
            .one(&state.db)
            .await?;
        if existing.is_none() {
            break;
        }
        attempts += 1;
        if attempts > 5 {
            return Err(ApiError::Conflict(
                "could not allocate a unique machine name".to_owned(),
            ));
        }
        let prefix: String = base_name.chars().take(59).collect();
        name = format!("{prefix}-{}", short_suffix(4));
    }

    let now = Utc::now().fixed_offset();
    let api_key = generate_opaque_token();
    let machine_id = next_id();
    let record = agent::ActiveModel {
        id: Set(machine_id),
        project_id: Set(project_id),
        name: Set(name.clone()),
        hostname: Set(String::new()),
        os: Set(String::new()),
        arch: Set(String::new()),
        agent_version: Set(None),
        updating_version: Set(None),
        token_hash: Set(hash_opaque_token(&api_key)),
        api_key: Set(Some(api_key)),
        status: Set("offline".to_owned()),
        last_seen_at: Set(None),
        uptime_seconds: Set(None),
        cpu_percent: Set(None),
        memory_used_bytes: Set(None),
        memory_total_bytes: Set(None),
        disk_used_bytes: Set(None),
        disk_total_bytes: Set(None),
        provider_kind: Set(None),
        provider_version: Set(None),
        host_info: Set(json!({})),
        provider_info: Set(json!([])),
        providers: Set(Some(json!([]))),
        metadata: Set(json!({
            "protocol_version": AGENT_PROTOCOL_VERSION,
            "transient": false,
            "persistent": true,
        })),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&state.db)
    .await?;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "machine.create",
        Some(machine_id.to_string()),
        json!({ "name": name }),
    )
    .await;

    Ok((
        axum::http::StatusCode::CREATED,
        Json(json!({
            "id": record.id.to_string(),
            "name": record.name,
        })),
    ))
}

pub async fn get_machine_install(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, machine_id)): Path<(i64, i64)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::AgentsManage,
    )
    .await?;

    let machine = agent::Entity::find()
        .filter(agent::Column::Id.eq(machine_id))
        .filter(agent::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    let base_url = request_base_url(&state, &headers);
    Ok(Json(machine_install_json(
        machine.id,
        machine.api_key.as_deref(),
        Some(&base_url),
    )))
}

pub async fn regenerate_machine_api_key(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, machine_id)): Path<(i64, i64)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::AgentsManage,
    )
    .await?;

    let machine = agent::Entity::find()
        .filter(agent::Column::Id.eq(machine_id))
        .filter(agent::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    let api_key = generate_opaque_token();
    let mut active: agent::ActiveModel = machine.into();
    active.token_hash = Set(hash_opaque_token(&api_key));
    active.api_key = Set(Some(api_key.clone()));
    active.updated_at = Set(Utc::now().fixed_offset());
    active.update(&state.db).await?;
    state.agent_hub.disconnect(&machine_id).await;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "machine.api_key.regenerate",
        Some(machine_id.to_string()),
        json!({}),
    )
    .await;

    let base_url = request_base_url(&state, &headers);
    Ok(Json(machine_install_json(
        machine_id,
        Some(&api_key),
        Some(&base_url),
    )))
}

#[derive(Debug, Deserialize)]
pub struct RenameAgentRequest {
    pub name: String,
}

pub async fn rename_agent(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
    Json(payload): Json<RenameAgentRequest>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::AgentsManage,
    )
    .await?;

    let payload_name = payload.name.trim();
    if payload_name.is_empty() || payload_name.chars().count() > 100 {
        return Err(ApiError::Validation(
            "machine name must be between 1 and 100 characters".to_owned(),
        ));
    }
    let new_name = sanitize_field(payload_name, "agent", 100);

    let current = agent::Entity::find()
        .filter(agent::Column::Id.eq(agent_id))
        .filter(agent::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    let conflict = agent::Entity::find()
        .filter(agent::Column::ProjectId.eq(project_id))
        .filter(agent::Column::Name.eq(&new_name))
        .filter(agent::Column::Id.ne(agent_id))
        .one(&state.db)
        .await?;
    if conflict.is_some() {
        return Err(ApiError::Conflict(
            "a machine with this name already exists".to_owned(),
        ));
    }

    let mut active: agent::ActiveModel = current.into();
    active.name = Set(new_name.clone());
    active.updated_at = Set(Utc::now().fixed_offset());
    active.update(&state.db).await?;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "agent.rename",
        Some(agent_id.to_string()),
        json!({ "name": new_name }),
    )
    .await;

    Ok(Json(json!({
        "id": agent_id.to_string(),
        "name": new_name,
    })))
}

pub async fn rename_machine(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, machine_id)): Path<(i64, i64)>,
    Json(payload): Json<RenameAgentRequest>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::AgentsManage,
    )
    .await?;

    let payload_name = payload.name.trim();
    if payload_name.is_empty() || payload_name.chars().count() > 100 {
        return Err(ApiError::Validation(
            "machine name must be between 1 and 100 characters".to_owned(),
        ));
    }
    let new_name = sanitize_field(payload_name, "machine", 100);
    let now = Utc::now().fixed_offset();

    if let Some(current) = agent::Entity::find()
        .filter(agent::Column::Id.eq(machine_id))
        .filter(agent::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
    {
        let conflict = agent::Entity::find()
            .filter(agent::Column::ProjectId.eq(project_id))
            .filter(agent::Column::Name.eq(&new_name))
            .filter(agent::Column::Id.ne(machine_id))
            .one(&state.db)
            .await?;
        if conflict.is_some() {
            return Err(ApiError::Conflict(
                "a machine with this name already exists".to_owned(),
            ));
        }
        let mut active: agent::ActiveModel = current.into();
        active.name = Set(new_name.clone());
        active.updated_at = Set(now);
        active.update(&state.db).await?;
        audit(
            &state.db,
            Some(project_id),
            Some(auth_session.user.id),
            "agent.rename",
            Some(machine_id.to_string()),
            json!({ "name": new_name }),
        )
        .await;
        return Ok(Json(json!({
            "id": machine_id.to_string(),
            "name": new_name,
        })));
    }

    let resource = agent_resource::Entity::find_by_id(machine_id)
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    let host = agent::Entity::find()
        .filter(agent::Column::Id.eq(resource.agent_id))
        .filter(agent::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    let mut active: agent_resource::ActiveModel = resource.into();
    active.display_name = Set(Some(new_name.clone()));
    active.updated_at = Set(now);
    active.update(&state.db).await?;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "resource.rename",
        Some(machine_id.to_string()),
        json!({ "name": new_name, "agent": host.name }),
    )
    .await;

    Ok(Json(json!({
        "id": machine_id.to_string(),
        "name": new_name,
    })))
}

pub async fn delete_agent(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
) -> ApiResult<axum::http::StatusCode> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::AgentsManage,
    )
    .await?;

    let agent = agent::Entity::find()
        .filter(agent::Column::Id.eq(agent_id))
        .filter(agent::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    agent::Entity::delete_by_id(agent.id)
        .exec(&state.db)
        .await?;
    let _ = remove_owner_avatar(&state.db, "agent", agent_id).await;
    state.agent_hub.disconnect(&agent_id).await;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "agent.delete",
        Some(agent.id.to_string()),
        json!({ "name": agent.name }),
    )
    .await;

    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Public enrollment endpoint called by `managez-agent enroll`/`transient`.
/// The machine's API key authenticates and identifies the existing machine row,
/// so reinstalling the agent never loses machine metadata or history.
pub async fn enroll(
    State(state): State<AppState>,
    Json(payload): Json<EnrollmentRequest>,
) -> ApiResult<Json<EnrollmentResponse>> {
    let api_key = payload.api_key.trim();
    if api_key.is_empty() {
        return Err(ApiError::Unauthorized);
    }
    let key_hash = hash_opaque_token(api_key);
    let now = Utc::now().fixed_offset();

    let record = agent::Entity::find()
        .filter(agent::Column::TokenHash.eq(&key_hash))
        .one(&state.db)
        .await?
        .ok_or_else(|| ApiError::Validation("invalid machine API key".to_owned()))?;

    let agent_id = record.id;
    let project_id = record.project_id;
    let machine_name = record.name.clone();
    let persistent = is_persistent_machine(&record);
    let missing_api_key = record.api_key.is_none();
    let hostname = sanitize_field(&payload.hostname, "unknown", 128);
    let os = sanitize_field(&payload.os, "unknown", 32);
    let arch = sanitize_field(&payload.arch, "unknown", 32);
    let agent_version = payload
        .agent_version
        .as_deref()
        .map(|v| sanitize_field(v, "", 64))
        .filter(|v| !v.is_empty());

    let mut active: agent::ActiveModel = record.into();
    active.hostname = Set(hostname.clone());
    active.os = Set(os);
    active.arch = Set(arch);
    active.agent_version = Set(agent_version);
    if missing_api_key {
        active.api_key = Set(Some(api_key.to_owned()));
    }
    active.metadata = Set(json!({
        "protocol_version": AGENT_PROTOCOL_VERSION,
        "transient": payload.transient,
        "persistent": persistent,
    }));
    active.updated_at = Set(now);
    active.update(&state.db).await?;
    state.agent_hub.disconnect(&agent_id).await;

    audit(
        &state.db,
        Some(project_id),
        None,
        "agent.enroll",
        Some(agent_id.to_string()),
        json!({ "name": machine_name, "hostname": hostname, "reinstalled": true }),
    )
    .await;

    tracing::info!(%agent_id, agent_name = %machine_name, "agent enrolled");

    Ok(Json(EnrollmentResponse {
        agent_id,
        agent_token: api_key.to_owned(),
        heartbeat_interval_seconds: DEFAULT_HEARTBEAT_INTERVAL_SECS,
    }))
}

fn extract_agent_token(headers: &HeaderMap) -> Option<String> {
    if let Some(value) = headers
        .get("x-managez-agent-token")
        .and_then(|v| v.to_str().ok())
    {
        let value = value.trim();
        if !value.is_empty() {
            return Some(value.to_owned());
        }
    }
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

pub async fn connect_agent(
    State(state): State<AppState>,
    Path(agent_id): Path<i64>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let token = extract_agent_token(&headers).ok_or(ApiError::Unauthorized)?;
    let agent = agent::Entity::find_by_id(agent_id)
        .one(&state.db)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    if hash_opaque_token(&token) != agent.token_hash {
        return Err(ApiError::Unauthorized);
    }

    Ok(ws.on_upgrade(move |socket| handle_agent_socket(state, agent_id, socket)))
}

async fn handle_agent_socket(state: AppState, agent_id: i64, socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::channel::<ServerToAgent>(32);
    let connection_id = state.agent_hub.register(agent_id, tx).await;

    tracing::info!(%agent_id, "agent connected");
    if let Err(err) = record_status(&state.db, agent_id, "online").await {
        tracing::warn!(%agent_id, error = %err, "failed to mark agent online");
    }

    let connected = ServerToAgent::Connected {
        protocol_version: AGENT_PROTOCOL_VERSION,
        heartbeat_interval_seconds: DEFAULT_HEARTBEAT_INTERVAL_SECS,
        server_version: managez_core::BUILD_VERSION.to_owned(),
    };
    if let Ok(text) = serde_json::to_string(&connected) {
        if let Err(err) = sink.send(Message::Text(text.into())).await {
            tracing::warn!(%agent_id, error = %err, "failed to send connected message");
        }
    }

    loop {
        tokio::select! {
            outbound = rx.recv() => {
                let Some(message) = outbound else { break; };
                let Ok(text) = serde_json::to_string(&message) else { continue; };
                if sink.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            inbound = stream.next() => {
                match inbound {
                    Some(Ok(Message::Text(text))) => {
                        match serde_json::from_str::<AgentToServer>(&text) {
                            Ok(AgentToServer::Heartbeat {
                                protocol_version,
                                agent_version,
                                uptime_seconds,
                                metrics,
                                virtualization,
                                virtualizations,
                                host_info,
                            }) => {
                                if protocol_version != AGENT_PROTOCOL_VERSION {
                                    tracing::warn!(%agent_id, protocol_version, "agent protocol version mismatch");
                                }
                                if let Err(err) = record_heartbeat(&state.db, agent_id, &agent_version, uptime_seconds, metrics, host_info.as_ref()).await {
                                    tracing::warn!(%agent_id, error = %err, "failed to persist agent heartbeat");
                                }
                                let mut snapshots = if virtualizations.is_empty() {
                                    virtualization.into_iter().collect::<Vec<_>>()
                                } else {
                                    virtualizations
                                };
                                snapshots.retain(|snapshot| !snapshot.provider.trim().is_empty());
                                if let Err(err) = sync_virtualization(&state.db, agent_id, &snapshots, true).await {
                                    tracing::warn!(%agent_id, error = %err, "failed to sync virtualization resources");
                                }
                                if let Ok(ack) = serde_json::to_string(&ServerToAgent::HeartbeatAck) {
                                    if sink.send(Message::Text(ack.into())).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            Ok(AgentToServer::TerminalOutput { session_id, data }) => {
                                state
                                    .terminal_hub
                                    .publish(session_id, TerminalEvent::Output(data))
                                    .await;
                            }
                            Ok(AgentToServer::TerminalClosed { session_id, reason }) => {
                                state
                                    .terminal_hub
                                    .publish(session_id, TerminalEvent::Closed(reason))
                                    .await;
                            }
                            Ok(AgentToServer::VncOutput { session_id, data }) => {
                                state
                                    .vnc_hub
                                    .publish(session_id, VncEvent::Data(data))
                                    .await;
                            }
                            Ok(AgentToServer::VncClosed { session_id, reason }) => {
                                state
                                    .vnc_hub
                                    .publish(session_id, VncEvent::Closed(reason))
                                    .await;
                            }
                            Ok(AgentToServer::ActionResult { action, success, message }) => {
                                if success {
                                    tracing::info!(%agent_id, action = action.as_str(), "agent action accepted");
                                } else {
                                    tracing::warn!(%agent_id, action = action.as_str(), %message, "agent action failed");
                                }
                            }
                            Ok(AgentToServer::VirtualizationActionResult {
                                action_id,
                                resource_id,
                                action,
                                success,
                                message,
                                snapshot,
                                snapshots,
                            }) => {
                                if success {
                                    tracing::info!(%agent_id, %action_id, %resource_id, action = action.as_str(), "virtualization action accepted");
                                } else {
                                    tracing::warn!(%agent_id, %action_id, %resource_id, action = action.as_str(), %message, "virtualization action failed");
                                }
                                let mut refreshed = if snapshots.is_empty() {
                                    snapshot.into_iter().collect::<Vec<_>>()
                                } else {
                                    snapshots
                                };
                                refreshed.retain(|snapshot| !snapshot.provider.trim().is_empty());
                                if !refreshed.is_empty() {
                                    if let Err(err) = sync_virtualization(&state.db, agent_id, &refreshed, false).await {
                                        tracing::warn!(%agent_id, error = %err, "failed to sync virtualization resources after action");
                                    }
                                }
                            }
                            Ok(AgentToServer::DockerInspect {
                                request_id,
                                success,
                                message,
                                config,
                            }) => {
                                state
                                    .docker_hub
                                    .resolve(
                                        request_id,
                                        DockerResponse::Inspect {
                                            success,
                                            message,
                                            config,
                                        },
                                    )
                                    .await;
                            }
                            Ok(AgentToServer::FileResponse {
                                request_id,
                                success,
                                message,
                                entries,
                                content,
                            }) => {
                                let response = match content {
                                    Some(content) => FileResponse::Content {
                                        success,
                                        message,
                                        content,
                                    },
                                    None => FileResponse::Entries {
                                        success,
                                        message,
                                        entries,
                                    },
                                };
                                state.file_hub.resolve(request_id, response).await;
                            }
                            Ok(AgentToServer::DockerLogs {
                                request_id,
                                success,
                                message,
                                logs,
                            }) => {
                                state
                                    .docker_hub
                                    .resolve(
                                        request_id,
                                        DockerResponse::Logs {
                                            success,
                                            message,
                                            logs,
                                        },
                                    )
                                    .await;
                            }
                            Ok(AgentToServer::UpdateStatus {
                                target_version,
                                state: update_state,
                                message,
                            }) => {
                                tracing::info!(%agent_id, %target_version, %update_state, "agent reported update status");
                                if let Err(err) = record_update_status(&state.db, agent_id, &target_version, &update_state, message.as_deref()).await {
                                    tracing::warn!(%agent_id, error = %err, "failed to persist agent update status");
                                }
                            }
                            Ok(AgentToServer::DockerImages {
                                request_id,
                                success,
                                message,
                                images,
                            }) => {
                                state
                                    .docker_hub
                                    .resolve(
                                        request_id,
                                        DockerResponse::Images {
                                            success,
                                            message,
                                            images,
                                        },
                                    )
                                    .await;
                            }
                            Ok(AgentToServer::DockerOperation {
                                request_id,
                                success,
                                message,
                                resource_id,
                                snapshot,
                                snapshots,
                            }) => {
                                let mut refreshed = if snapshots.is_empty() {
                                    snapshot.into_iter().collect::<Vec<_>>()
                                } else {
                                    snapshots
                                };
                                refreshed.retain(|snapshot| !snapshot.provider.trim().is_empty());
                                if !refreshed.is_empty() {
                                    if let Err(err) = sync_virtualization(&state.db, agent_id, &refreshed, false).await {
                                        tracing::warn!(%agent_id, error = %err, "failed to sync virtualization resources after Docker operation");
                                    }
                                }
                                state
                                    .docker_hub
                                    .resolve(
                                        request_id,
                                        DockerResponse::Operation {
                                            success,
                                            message,
                                            resource_id,
                                        },
                                    )
                                    .await;
                            }
                            Err(err) => tracing::warn!(%agent_id, error = %err, "invalid agent message"),
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        if sink.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(err)) => {
                        tracing::warn!(%agent_id, error = %err, "agent websocket error");
                        break;
                    }
                    _ => {}
                }
            }
        }
    }

    state
        .docker_hub
        .fail_connection(agent_id, connection_id, "agent disconnected")
        .await;
    state
        .file_hub
        .fail_connection(agent_id, connection_id, "agent disconnected")
        .await;
    let was_current = state.agent_hub.unregister(&agent_id, connection_id).await;
    state
        .terminal_hub
        .close_connection_sessions(agent_id, connection_id, "agent disconnected")
        .await;
    state
        .vnc_hub
        .close_connection_sessions(agent_id, connection_id, "agent disconnected")
        .await;
    if was_current {
        match agent::Entity::find_by_id(agent_id).one(&state.db).await {
            Ok(Some(record)) if is_transient_agent(&record) && !is_persistent_machine(&record) => {
                if let Err(err) = record_status(&state.db, agent_id, "offline").await {
                    tracing::warn!(%agent_id, error = %err, "failed to mark transient agent offline");
                }
                let record_name = record.name.clone();
                let cleanup_state = state.clone();
                tokio::spawn(async move {
                    // Give transient agents that are self-updating a window to
                    // reconnect with the same credentials before deleting them.
                    tokio::time::sleep(std::time::Duration::from_secs(15)).await;
                    if cleanup_state.agent_hub.is_online(&agent_id).await {
                        return;
                    }
                    if let Err(err) = agent::Entity::delete_by_id(agent_id)
                        .exec(&cleanup_state.db)
                        .await
                    {
                        tracing::warn!(%agent_id, error = %err, "failed to remove transient agent");
                        return;
                    }
                    let _ = remove_owner_avatar(&cleanup_state.db, "agent", agent_id).await;
                    tracing::info!(%agent_id, agent_name = %record_name, "transient agent disconnected and removed");
                });
                tracing::info!(%agent_id, "transient agent disconnected; cleanup scheduled");
            }
            Ok(Some(record)) if record.updating_version.is_some() => {
                // During a self-update the old process exits and the new build
                // reconnects immediately. Keep the machine online for a short
                // grace window instead of flapping offline on every update.
                let offline_state = state.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                    if offline_state.agent_hub.is_online(&agent_id).await {
                        return;
                    }
                    if let Err(err) = record_status(&offline_state.db, agent_id, "offline").await {
                        tracing::warn!(%agent_id, error = %err, "failed to mark updated agent offline");
                    }
                });
                tracing::info!(%agent_id, "agent disconnected while updating; keeping it online during reconnect");
            }
            Ok(_) => {
                if let Err(err) = record_status(&state.db, agent_id, "offline").await {
                    tracing::warn!(%agent_id, error = %err, "failed to mark agent offline");
                }
                tracing::info!(%agent_id, "agent disconnected");
            }
            Err(err) => {
                tracing::warn!(%agent_id, error = %err, "failed to inspect disconnected agent");
            }
        }
    }
}
