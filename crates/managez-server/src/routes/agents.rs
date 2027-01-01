use axum::Json;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use chrono::{Duration, Utc};
use futures_util::{SinkExt, StreamExt};
use managez_auth::{generate_opaque_token, hash_opaque_token};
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

#[derive(Debug, Deserialize)]
pub struct TerminalQuery {
    #[serde(default = "default_terminal_cols")]
    pub cols: u16,
    #[serde(default = "default_terminal_rows")]
    pub rows: u16,
}

fn default_terminal_cols() -> u16 {
    120
}

fn default_terminal_rows() -> u16 {
    32
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum TerminalClientMessage {
    Input { data: String },
    Resize { cols: u16, rows: u16 },
    Close,
}

pub async fn connect_terminal(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
    Query(query): Query<TerminalQuery>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    connect_terminal_inner(state, auth_session, project_id, agent_id, None, query, ws).await
}

pub async fn connect_resource_terminal(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id, resource_id)): Path<(i64, i64, String)>,
    Query(query): Query<TerminalQuery>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let resource = agent_resource::Entity::find()
        .filter(agent_resource::Column::AgentId.eq(agent_id))
        .filter(agent_resource::Column::ResourceId.eq(resource_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    connect_terminal_inner(
        state,
        auth_session,
        project_id,
        agent_id,
        Some(resource.resource_id),
        query,
        ws,
    )
    .await
}

async fn connect_terminal_inner(
    state: AppState,
    auth_session: AuthSession,
    project_id: i64,
    agent_id: i64,
    resource_id: Option<String>,
    query: TerminalQuery,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::ConsoleAccess,
    )
    .await?;

    agent::Entity::find()
        .filter(agent::Column::Id.eq(agent_id))
        .filter(agent::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    if !state.agent_hub.is_online(&agent_id).await {
        return Err(ApiError::Conflict("agent is offline".to_owned()));
    }

    let cols = query.cols.clamp(10, 500);
    let rows = query.rows.clamp(5, 200);
    Ok(ws.on_upgrade(move |socket| {
        handle_terminal_socket(state, agent_id, resource_id, cols, rows, socket)
    }))
}

async fn handle_terminal_socket(
    state: AppState,
    agent_id: i64,
    resource_id: Option<String>,
    cols: u16,
    rows: u16,
    socket: WebSocket,
) {
    let (mut sink, mut stream) = socket.split();

    let Some(connection_id) = state.agent_hub.connection_id(&agent_id).await else {
        let payload = json!({ "type": "error", "message": "agent is offline" }).to_string();
        let _ = sink.send(Message::Text(payload.into())).await;
        return;
    };

    let session_id = next_id();
    let (event_tx, mut event_rx) = mpsc::channel::<TerminalEvent>(256);
    state
        .terminal_hub
        .register(session_id, agent_id, connection_id, event_tx)
        .await;

    let open = ServerToAgent::TerminalOpen {
        session_id,
        cols,
        rows,
        resource_id: resource_id.clone(),
    };
    if !state
        .agent_hub
        .send_on_connection(&agent_id, connection_id, &open)
        .await
    {
        state.terminal_hub.unregister(session_id).await;
        let payload = json!({ "type": "error", "message": "agent is not connected" }).to_string();
        let _ = sink.send(Message::Text(payload.into())).await;
        return;
    }

    tracing::info!(%agent_id, %session_id, resource_id = ?resource_id, cols, rows, "terminal session opened");

    loop {
        tokio::select! {
            event = event_rx.recv() => {
                let Some(event) = event else { break; };
                match event {
                    TerminalEvent::Output(data) => {
                        let payload = json!({ "type": "output", "data": data }).to_string();
                        if sink.send(Message::Text(payload.into())).await.is_err() {
                            break;
                        }
                    }
                    TerminalEvent::Closed(reason) => {
                        let payload = json!({ "type": "closed", "reason": reason }).to_string();
                        let _ = sink.send(Message::Text(payload.into())).await;
                        break;
                    }
                }
            }
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        match serde_json::from_str::<TerminalClientMessage>(&text) {
                            Ok(TerminalClientMessage::Input { data }) => {
                                if data.len() > 64 * 1024 {
                                    let payload = json!({ "type": "error", "message": "terminal input too large" }).to_string();
                                    let _ = sink.send(Message::Text(payload.into())).await;
                                    continue;
                                }
                                let message = ServerToAgent::TerminalInput {
                                    session_id,
                                    data,
                                };
                                if !state.agent_hub.send_on_connection(&agent_id, connection_id, &message).await {
                                    break;
                                }
                            }
                            Ok(TerminalClientMessage::Resize { cols, rows }) => {
                                let message = ServerToAgent::TerminalResize {
                                    session_id,
                                    cols: cols.clamp(10, 500),
                                    rows: rows.clamp(5, 200),
                                };
                                if !state.agent_hub.send_on_connection(&agent_id, connection_id, &message).await {
                                    break;
                                }
                            }
                            Ok(TerminalClientMessage::Close) => break,
                            Err(err) => {
                                let payload = json!({ "type": "error", "message": format!("invalid terminal message: {err}") }).to_string();
                                let _ = sink.send(Message::Text(payload.into())).await;
                                break;
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        if sink.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(err)) => {
                        tracing::debug!(%agent_id, %session_id, error = %err, "terminal websocket error");
                        break;
                    }
                    _ => {}
                }
            }
        }
    }

    state.terminal_hub.unregister(session_id).await;
    state
        .agent_hub
        .send_on_connection(
            &agent_id,
            connection_id,
            &ServerToAgent::TerminalClose { session_id },
        )
        .await;
    let _ = sink.close().await;
    tracing::info!(%agent_id, %session_id, "terminal session closed");
}

pub async fn connect_vnc(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    connect_vnc_inner(state, auth_session, project_id, agent_id, None, ws).await
}

pub async fn connect_resource_vnc(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id, resource_id)): Path<(i64, i64, String)>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let resource = agent_resource::Entity::find()
        .filter(agent_resource::Column::AgentId.eq(agent_id))
        .filter(agent_resource::Column::ResourceId.eq(resource_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    connect_vnc_inner(
        state,
        auth_session,
        project_id,
        agent_id,
        Some(resource.resource_id),
        ws,
    )
    .await
}

async fn connect_vnc_inner(
    state: AppState,
    auth_session: AuthSession,
    project_id: i64,
    agent_id: i64,
    resource_id: Option<String>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::ConsoleAccess,
    )
    .await?;

    agent::Entity::find()
        .filter(agent::Column::Id.eq(agent_id))
        .filter(agent::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    if !state.agent_hub.is_online(&agent_id).await {
        return Err(ApiError::Conflict("agent is offline".to_owned()));
    }

    Ok(ws.on_upgrade(move |socket| handle_vnc_socket(state, agent_id, resource_id, socket)))
}

async fn handle_vnc_socket(
    state: AppState,
    agent_id: i64,
    resource_id: Option<String>,
    socket: WebSocket,
) {
    let (mut sink, mut stream) = socket.split();

    let Some(connection_id) = state.agent_hub.connection_id(&agent_id).await else {
        let _ = sink.close().await;
        return;
    };

    let session_id = next_id();
    let (event_tx, mut event_rx) = mpsc::channel::<VncEvent>(256);
    state
        .vnc_hub
        .register(session_id, agent_id, connection_id, event_tx)
        .await;

    let open = ServerToAgent::VncOpen {
        session_id,
        resource_id,
    };
    if !state
        .agent_hub
        .send_on_connection(&agent_id, connection_id, &open)
        .await
    {
        state.vnc_hub.unregister(session_id).await;
        let _ = sink.close().await;
        return;
    }

    tracing::info!(%agent_id, %session_id, "VNC session opened");
    let mut close_reason: Option<String> = None;

    loop {
        tokio::select! {
            event = event_rx.recv() => {
                let Some(event) = event else { break; };
                match event {
                    VncEvent::Data(data) => {
                        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&data) else {
                            tracing::warn!(%agent_id, %session_id, "invalid base64 from agent VNC");
                            break;
                        };
                        if sink.send(Message::Binary(bytes.into())).await.is_err() {
                            break;
                        }
                    }
                    VncEvent::Closed(reason) => {
                        if let Some(reason) = reason.as_deref() {
                            tracing::info!(%agent_id, %session_id, %reason, "VNC session closed by agent");
                        }
                        close_reason = reason;
                        break;
                    }
                }
            }
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Binary(bytes))) => {
                        if bytes.len() > 64 * 1024 {
                            tracing::warn!(%agent_id, %session_id, "VNC input frame too large");
                            break;
                        }
                        let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
                        let message = ServerToAgent::VncInput { session_id, data };
                        if !state
                            .agent_hub
                            .send_on_connection(&agent_id, connection_id, &message)
                            .await
                        {
                            break;
                        }
                    }
                    Some(Ok(Message::Text(_))) => {
                        // noVNC speaks binary RFB; ignore unexpected text frames.
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        if sink.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(err)) => {
                        tracing::debug!(%agent_id, %session_id, error = %err, "VNC websocket error");
                        break;
                    }
                    _ => {}
                }
            }
        }
    }

    state.vnc_hub.unregister(session_id).await;
    state
        .agent_hub
        .send_on_connection(
            &agent_id,
            connection_id,
            &ServerToAgent::VncClose { session_id },
        )
        .await;
    if let Some(reason) = close_reason {
        // WebSocket close reasons are limited to 123 UTF-8 bytes. Keeping the
        // reason lets the browser show why the VNC connection failed (for
        // example because no VNC server is listening on the agent host).
        let mut reason = reason;
        while reason.len() > 120 {
            reason.pop();
        }
        let _ = sink
            .send(Message::Close(Some(CloseFrame {
                code: 1011,
                reason: reason.into(),
            })))
            .await;
    } else {
        let _ = sink.send(Message::Close(None)).await;
    }
    tracing::info!(%agent_id, %session_id, "VNC session closed");
}

async fn record_status(
    db: &DatabaseConnection,
    agent_id: i64,
    status: &str,
) -> Result<(), sea_orm::DbErr> {
    let now = Utc::now().fixed_offset();
    let mut active = agent::ActiveModel {
        id: Set(agent_id),
        status: Set(status.to_owned()),
        updated_at: Set(now),
        ..Default::default()
    };
    if status == "offline" {
        active.updating_version = Set(None);
    }
    active.update(db).await?;
    if status == "offline" {
        let resources = agent_resource::Entity::find()
            .filter(agent_resource::Column::AgentId.eq(agent_id))
            .all(db)
            .await?;
        for resource in resources {
            if resource.state != "offline" || resource.status.is_some() {
                let mut active: agent_resource::ActiveModel = resource.into();
                active.state = Set("offline".to_owned());
                active.status = Set(None);
                active.updated_at = Set(now);
                active.update(db).await?;
            }
        }
    }
    Ok(())
}

async fn record_update_status(
    db: &DatabaseConnection,
    agent_id: i64,
    target_version: &str,
    update_state: &str,
    _message: Option<&str>,
) -> Result<(), sea_orm::DbErr> {
    let now = Utc::now().fixed_offset();
    let mut active = agent::ActiveModel {
        id: Set(agent_id),
        updated_at: Set(now),
        ..Default::default()
    };
    match update_state {
        "updating" => active.updating_version = Set(Some(target_version.to_owned())),
        "failed" => active.updating_version = Set(None),
        _ => {}
    }
    active.update(db).await?;
    Ok(())
}

async fn record_heartbeat(
    db: &DatabaseConnection,
    agent_id: i64,
    agent_version: &str,
    uptime_seconds: u64,
    metrics: AgentMetrics,
    host_info: Option<&HostInfo>,
) -> Result<(), sea_orm::DbErr> {
    let now = Utc::now().fixed_offset();
    let cpu_percent = if metrics.cpu_percent.is_finite() {
        metrics.cpu_percent as f64
    } else {
        0.0
    };
    let memory_used = clamp_i64(metrics.memory_used_bytes);
    let memory_total = clamp_i64(metrics.memory_total_bytes);
    let disk_used = clamp_i64(metrics.disk_used_bytes);
    let disk_total = clamp_i64(metrics.disk_total_bytes);
    let mut active = agent::ActiveModel {
        id: Set(agent_id),
        status: Set("online".to_owned()),
        last_seen_at: Set(Some(now)),
        uptime_seconds: Set(Some(clamp_i64(uptime_seconds))),
        cpu_percent: Set(Some(cpu_percent)),
        memory_used_bytes: Set(Some(memory_used)),
        memory_total_bytes: Set(Some(memory_total)),
        disk_used_bytes: Set(Some(disk_used)),
        disk_total_bytes: Set(Some(disk_total)),
        updated_at: Set(now),
        ..Default::default()
    };
    if !agent_version.is_empty() {
        active.agent_version = Set(Some(agent_version.to_owned()));
        if agent_version == managez_core::BUILD_VERSION {
            active.updating_version = Set(None);
        }
    }
    if let Some(info) = host_info {
        active.host_info = Set(host_info_json(info));
    }
    active.update(db).await?;

    agent_metric::ActiveModel {
        id: Set(next_id()),
        agent_id: Set(agent_id),
        recorded_at: Set(now),
        cpu_percent: Set(cpu_percent),
        memory_used_bytes: Set(memory_used),
        memory_total_bytes: Set(memory_total),
        disk_used_bytes: Set(disk_used),
        disk_total_bytes: Set(disk_total),
    }
    .insert(db)
    .await?;
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct AgentMetricsQuery {
    #[serde(default)]
    pub minutes: Option<i64>,
}

pub async fn get_agent_metrics(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
    Query(query): Query<AgentMetricsQuery>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::AgentsMetricsRead,
    )
    .await?;

    agent::Entity::find()
        .filter(agent::Column::Id.eq(agent_id))
        .filter(agent::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    let minutes = query.minutes.unwrap_or(60).clamp(5, 24 * 60);
    let cutoff = (Utc::now() - Duration::minutes(minutes)).fixed_offset();
    let samples = agent_metric::Entity::find()
        .filter(agent_metric::Column::AgentId.eq(agent_id))
        .filter(agent_metric::Column::RecordedAt.gte(cutoff))
        .order_by_asc(agent_metric::Column::RecordedAt)
        .all(&state.db)
        .await?;

    let items: Vec<Value> = samples
        .into_iter()
        .map(|sample| {
            json!({
                "recorded_at": sample.recorded_at,
                "cpu_percent": sample.cpu_percent,
                "memory_used_bytes": sample.memory_used_bytes,
                "memory_total_bytes": sample.memory_total_bytes,
                "disk_used_bytes": sample.disk_used_bytes,
                "disk_total_bytes": sample.disk_total_bytes,
            })
        })
        .collect();

    Ok(Json(json!({
        "agent_id": agent_id.to_string(),
        "minutes": minutes,
        "samples": items,
    })))
}

pub async fn get_machine_metrics(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, machine_id)): Path<(i64, i64)>,
    Query(query): Query<AgentMetricsQuery>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::AgentsMetricsRead,
    )
    .await?;

    let minutes = query.minutes.unwrap_or(60).clamp(5, 24 * 60);
    let cutoff = (Utc::now() - Duration::minutes(minutes)).fixed_offset();

    if agent::Entity::find()
        .filter(agent::Column::Id.eq(machine_id))
        .filter(agent::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
        .is_some()
    {
        let samples = agent_metric::Entity::find()
            .filter(agent_metric::Column::AgentId.eq(machine_id))
            .filter(agent_metric::Column::RecordedAt.gte(cutoff))
            .order_by_asc(agent_metric::Column::RecordedAt)
            .all(&state.db)
            .await?;
        let items: Vec<Value> = samples
            .into_iter()
            .map(|sample| {
                json!({
                    "recorded_at": sample.recorded_at,
                    "cpu_percent": sample.cpu_percent,
                    "memory_used_bytes": sample.memory_used_bytes,
                    "memory_total_bytes": sample.memory_total_bytes,
                    "disk_used_bytes": sample.disk_used_bytes,
                    "disk_total_bytes": sample.disk_total_bytes,
                })
            })
            .collect();
        return Ok(Json(json!({
            "machine_id": machine_id.to_string(),
            "minutes": minutes,
            "samples": items,
        })));
    }

    let resource = agent_resource::Entity::find_by_id(machine_id)
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    agent::Entity::find()
        .filter(agent::Column::Id.eq(resource.agent_id))
        .filter(agent::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    let samples = agent_resource_metric::Entity::find()
        .filter(agent_resource_metric::Column::ResourceId.eq(machine_id))
        .filter(agent_resource_metric::Column::RecordedAt.gte(cutoff))
        .order_by_asc(agent_resource_metric::Column::RecordedAt)
        .all(&state.db)
        .await?;
    let items: Vec<Value> = samples
        .into_iter()
        .map(|sample| {
            json!({
                "recorded_at": sample.recorded_at,
                "cpu_percent": sample.cpu_percent.unwrap_or(0.0),
                "memory_used_bytes": sample.memory_used_bytes.unwrap_or(0),
                "memory_total_bytes": sample.memory_total_bytes.unwrap_or(0),
                "disk_used_bytes": sample.disk_used_bytes.unwrap_or(0),
                "disk_total_bytes": sample.disk_total_bytes.unwrap_or(0),
            })
        })
        .collect();

    Ok(Json(json!({
        "machine_id": machine_id.to_string(),
        "minutes": minutes,
        "samples": items,
    })))
}

#[derive(Debug, Deserialize)]
pub struct AgentActionRequest {
    pub action: String,
}

pub async fn agent_action(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
    Json(payload): Json<AgentActionRequest>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::ResourcesControl,
    )
    .await?;

    let agent = agent::Entity::find()
        .filter(agent::Column::Id.eq(agent_id))
        .filter(agent::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    let action = AgentAction::parse(payload.action.trim()).ok_or_else(|| {
        ApiError::Validation("action must be one of: shutdown, reboot".to_owned())
    })?;

    if !state.agent_hub.is_online(&agent_id).await {
        return Err(ApiError::Conflict("agent is offline".to_owned()));
    }
    if !state
        .agent_hub
        .send(&agent_id, &ServerToAgent::Action { action })
        .await
    {
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "agent.action",
        Some(agent.id.to_string()),
        json!({ "name": agent.name, "action": action.as_str() }),
    )
    .await;

    Ok((
        axum::http::StatusCode::ACCEPTED,
        Json(json!({ "ok": true, "action": action.as_str() })),
    ))
}

pub async fn update_agent(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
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

    if is_transient_agent(&agent) {
        return Err(ApiError::Conflict(
            "transient agents cannot be updated; stop and re-enroll the machine".to_owned(),
        ));
    }
    if !state.agent_hub.is_online(&agent_id).await {
        return Err(ApiError::Conflict("agent is offline".to_owned()));
    }

    let version = managez_core::BUILD_VERSION.to_owned();
    if agent.agent_version.as_deref() == Some(version.as_str()) {
        return Ok((
            axum::http::StatusCode::OK,
            Json(json!({
                "ok": true,
                "version": version,
                "message": "Agent is already running the server version.",
            })),
        ));
    }
    if agent.updating_version.as_deref() == Some(version.as_str()) {
        return Ok((
            axum::http::StatusCode::ACCEPTED,
            Json(json!({
                "ok": true,
                "version": version,
                "message": "Agent is already updating to the server version.",
            })),
        ));
    }
    if !state
        .agent_hub
        .send(
            &agent_id,
            &ServerToAgent::UpdateAgent {
                version: version.clone(),
            },
        )
        .await
    {
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }

    let update_record: agent::ActiveModel = agent.clone().into();
    let update_record = agent::ActiveModel {
        updating_version: Set(Some(version.clone())),
        updated_at: Set(Utc::now().fixed_offset()),
        ..update_record
    };
    let _ = update_record.update(&state.db).await;

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "agent.update",
        Some(agent.id.to_string()),
        json!({
            "name": agent.name,
            "from_version": agent.agent_version,
            "to_version": version,
        }),
    )
    .await;

    Ok((
        axum::http::StatusCode::ACCEPTED,
        Json(json!({ "ok": true, "version": version })),
    ))
}

async fn resource_json(
    db: &DatabaseConnection,
    resource: &agent_resource::Model,
    parent_online: bool,
    include_details: bool,
    include_metrics: bool,
) -> Result<Value, sea_orm::DbErr> {
    let avatar_url = versioned_avatar_url(db, "resource", resource.id).await?;
    let display_name = resource
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(&resource.name);
    let state = if parent_online {
        resource.state.clone()
    } else {
        "offline".to_owned()
    };
    let status = parent_online.then(|| resource.status.clone()).flatten();
    Ok(json!({
        "id": resource.id.to_string(),
        "agent_id": resource.agent_id.to_string(),
        "resource_id": resource.resource_id,
        "name": display_name,
        "reported_name": if include_details { json!(resource.name) } else { Value::Null },
        "avatar_url": avatar_url,
        "kind": resource.kind,
        "state": state,
        "status": if include_details { json!(status) } else { Value::Null },
        "cpu_percent": if include_metrics { json!(resource.cpu_percent) } else { Value::Null },
        "memory_used_bytes": if include_metrics { json!(resource.memory_used_bytes) } else { Value::Null },
        "memory_total_bytes": if include_metrics { json!(resource.memory_total_bytes) } else { Value::Null },
        "disk_used_bytes": if include_metrics { json!(resource.disk_used_bytes) } else { Value::Null },
        "disk_total_bytes": if include_metrics { json!(resource.disk_total_bytes) } else { Value::Null },
        "uptime_seconds": if include_metrics { json!(resource.uptime_seconds) } else { Value::Null },
        "node": if include_details { json!(resource.node) } else { Value::Null },
        "image": if include_details { json!(resource.image) } else { Value::Null },
        "vmid": if include_details { json!(resource.vmid) } else { Value::Null },
        "ports": if include_details { json!(resource.ports) } else { Value::Null },
    }))
}

fn truncate_field(raw: &str, max_len: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(max_len)
        .collect()
}

fn host_info_json(info: &HostInfo) -> Value {
    let clean = |value: &Option<String>, max: usize| -> Option<String> {
        value
            .as_deref()
            .map(|raw| truncate_field(raw, max))
            .filter(|value| !value.trim().is_empty())
    };
    json!({
        "os_name": clean(&info.os_name, 120),
        "os_version": clean(&info.os_version, 120),
        "kernel_version": clean(&info.kernel_version, 120),
        "machine_model": clean(&info.machine_model, 160),
        "cpu_model": clean(&info.cpu_model, 200),
        "cpu_physical_cores": info.cpu_physical_cores,
        "cpu_logical_cores": info.cpu_logical_cores,
        "memory_type": clean(&info.memory_type, 80),
        "memory_speed_mhz": info.memory_speed_mhz,
        "memory_total_bytes": info.memory_total_bytes.map(clamp_i64),
        "storage_devices": info.storage_devices.iter().take(24).map(|device| {
            json!({
                "name": truncate_field(&device.name, 160),
                "model": clean(&device.model, 200),
                "kind": clean(&device.kind, 40),
                "size_bytes": device.size_bytes.map(clamp_i64),
                "mount_point": clean(&device.mount_point, 200),
                "file_system": clean(&device.file_system, 60),
            })
        }).collect::<Vec<_>>(),
        "network_devices": info.network_devices.iter().take(32).map(|device| {
            json!({
                "name": truncate_field(&device.name, 120),
                "mac_address": clean(&device.mac_address, 60),
                "addresses": device.addresses.iter().take(8).map(|address| truncate_field(address, 100)).collect::<Vec<_>>(),
                "mtu": device.mtu,
            })
        }).collect::<Vec<_>>(),
        "network_services": info.network_services.iter().take(128).map(|service| {
            json!({
                "name": truncate_field(&service.name, 120),
                "source": truncate_field(&service.source, 20),
                "protocol": truncate_field(&service.protocol, 12),
                "address": truncate_field(&service.address, 100),
                "port": service.port,
                "target": clean(&service.target, 80),
            })
        }).collect::<Vec<_>>(),
    })
}

fn virtualization_info_json(info: &[VirtualizationInfoField]) -> Value {
    Value::Array(
        info.iter()
            .filter_map(|field| {
                let label = truncate_field(&field.label, 80);
                let value = truncate_field(&field.value, 300);
                if label.trim().is_empty() || value.trim().is_empty() {
                    None
                } else {
                    Some(json!({ "label": label, "value": value }))
                }
            })
            .take(24)
            .collect(),
    )
}

fn resource_provider_kind(kind: &str) -> &'static str {
    match kind {
        "container" => "docker",
        "lxc" | "vm" => "proxmox",
        _ => "",
    }
}

fn normalized_provider(snapshot: &VirtualizationSnapshot) -> Option<VirtualizationProvider> {
    let provider = truncate_field(&snapshot.provider, 32);
    if provider.is_empty() {
        return None;
    }
    let info = snapshot
        .info
        .iter()
        .filter_map(|field| {
            let label = truncate_field(&field.label, 80);
            let value = truncate_field(&field.value, 300);
            if label.trim().is_empty() || value.trim().is_empty() {
                None
            } else {
                Some(VirtualizationInfoField { label, value })
            }
        })
        .take(24)
        .collect();
    Some(VirtualizationProvider {
        provider,
        provider_version: snapshot
            .provider_version
            .as_deref()
            .map(|version| truncate_field(version, 64)),
        info,
    })
}

fn agent_has_provider(agent: &agent::Model, provider: &str) -> bool {
    stored_providers(agent)
        .iter()
        .any(|entry| entry.provider == provider)
}

fn stored_providers(agent: &agent::Model) -> Vec<VirtualizationProvider> {
    if let Some(Value::Array(items)) = agent.providers.as_ref() {
        let parsed: Vec<VirtualizationProvider> = items
            .iter()
            .filter_map(|item| serde_json::from_value(item.clone()).ok())
            .collect();
        if !parsed.is_empty() {
            return parsed;
        }
    }
    let Some(kind) = agent.provider_kind.as_deref() else {
        return Vec::new();
    };
    if kind.trim().is_empty() {
        return Vec::new();
    }
    let info = agent
        .provider_info
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let label = item.get("label")?.as_str()?.to_owned();
                    let value = item.get("value")?.as_str()?.to_owned();
                    Some(VirtualizationInfoField { label, value })
                })
                .collect()
        })
        .unwrap_or_default();
    vec![VirtualizationProvider {
        provider: kind.to_owned(),
        provider_version: agent.provider_version.clone(),
        info,
    }]
}

async fn sync_virtualization(
    db: &DatabaseConnection,
    agent_id: i64,
    snapshots: &[VirtualizationSnapshot],
    replace_all: bool,
) -> Result<(), sea_orm::DbErr> {
    if snapshots.is_empty() && !replace_all {
        return Ok(());
    }
    let now = Utc::now().fixed_offset();
    let existing_agent = agent::Entity::find_by_id(agent_id).one(db).await?;
    let mut providers = existing_agent
        .as_ref()
        .map(stored_providers)
        .unwrap_or_default();
    let mut synced_provider_names = std::collections::HashSet::new();
    if replace_all {
        providers.clear();
    }
    for snapshot in snapshots {
        let Some(provider) = normalized_provider(snapshot) else {
            continue;
        };
        synced_provider_names.insert(provider.provider.clone());
        if let Some(existing) = providers
            .iter_mut()
            .find(|existing| existing.provider == provider.provider)
        {
            *existing = provider;
        } else {
            providers.push(provider);
        }
    }
    let primary = providers.first().cloned();
    agent::ActiveModel {
        id: Set(agent_id),
        provider_kind: Set(primary.as_ref().map(|provider| provider.provider.clone())),
        provider_version: Set(primary
            .as_ref()
            .and_then(|provider| provider.provider_version.clone())),
        provider_info: Set(primary
            .as_ref()
            .map(|provider| virtualization_info_json(&provider.info))
            .unwrap_or_else(|| json!([]))),
        providers: Set(Some(json!(providers))),
        updated_at: Set(now),
        ..Default::default()
    }
    .update(db)
    .await?;

    let existing_resources = agent_resource::Entity::find()
        .filter(agent_resource::Column::AgentId.eq(agent_id))
        .all(db)
        .await?;
    let mut existing_by_provider_id: std::collections::HashMap<String, agent_resource::Model> =
        existing_resources
            .iter()
            .cloned()
            .map(|resource| (resource.resource_id.clone(), resource))
            .collect();
    let mut seen_ids = std::collections::HashSet::new();

    for snapshot in snapshots {
        for resource in &snapshot.resources {
            let resource_id = truncate_field(&resource.id, 200);
            if resource_id.is_empty() || !seen_ids.insert(resource_id.clone()) {
                continue;
            }
            let reported_name = truncate_field(&resource.name, 200);
            let kind = truncate_field(&resource.kind, 32);
            let state = resource.state.as_str().to_owned();
            let status = resource
                .status
                .as_deref()
                .map(|status| truncate_field(status, 200));
            let cpu_percent = resource.cpu_percent.map(|value| value as f64);
            let memory_used_bytes = resource.memory_used_bytes.map(clamp_i64);
            let memory_total_bytes = resource.memory_total_bytes.map(clamp_i64);
            let disk_used_bytes = resource.disk_used_bytes.map(clamp_i64);
            let disk_total_bytes = resource.disk_total_bytes.map(clamp_i64);
            let uptime_seconds = resource.uptime_seconds.map(clamp_i64);
            let node = resource
                .node
                .as_deref()
                .map(|node| truncate_field(node, 100));
            let image = resource
                .image
                .as_deref()
                .map(|image| truncate_field(image, 200));
            let vmid = resource.vmid.map(|vmid| vmid as i64);
            let ports = Some(json!(resource.ports));

            let stored = if let Some(existing) = existing_by_provider_id.remove(&resource_id) {
                let mut active: agent_resource::ActiveModel = existing.into();
                active.agent_id = Set(agent_id);
                active.resource_id = Set(resource_id.clone());
                active.name = Set(reported_name);
                active.kind = Set(kind);
                active.state = Set(state);
                active.status = Set(status);
                active.cpu_percent = Set(cpu_percent);
                active.memory_used_bytes = Set(memory_used_bytes);
                active.memory_total_bytes = Set(memory_total_bytes);
                active.disk_used_bytes = Set(disk_used_bytes);
                active.disk_total_bytes = Set(disk_total_bytes);
                active.uptime_seconds = Set(uptime_seconds);
                active.node = Set(node);
                active.image = Set(image);
                active.vmid = Set(vmid);
                active.ports = Set(ports.clone());
                active.updated_at = Set(now);
                active.update(db).await?
            } else {
                agent_resource::ActiveModel {
                    id: Set(next_id()),
                    agent_id: Set(agent_id),
                    resource_id: Set(resource_id.clone()),
                    name: Set(reported_name),
                    display_name: Set(None),
                    kind: Set(kind),
                    state: Set(state),
                    status: Set(status),
                    cpu_percent: Set(cpu_percent),
                    memory_used_bytes: Set(memory_used_bytes),
                    memory_total_bytes: Set(memory_total_bytes),
                    disk_used_bytes: Set(disk_used_bytes),
                    disk_total_bytes: Set(disk_total_bytes),
                    uptime_seconds: Set(uptime_seconds),
                    node: Set(node),
                    image: Set(image),
                    vmid: Set(vmid),
                    ports: Set(ports),
                    updated_at: Set(now),
                }
                .insert(db)
                .await?
            };

            if cpu_percent.is_some()
                || memory_used_bytes.is_some()
                || memory_total_bytes.is_some()
                || disk_used_bytes.is_some()
                || disk_total_bytes.is_some()
            {
                agent_resource_metric::ActiveModel {
                    id: Set(next_id()),
                    resource_id: Set(stored.id),
                    recorded_at: Set(now),
                    cpu_percent: Set(cpu_percent),
                    memory_used_bytes: Set(memory_used_bytes),
                    memory_total_bytes: Set(memory_total_bytes),
                    disk_used_bytes: Set(disk_used_bytes),
                    disk_total_bytes: Set(disk_total_bytes),
                }
                .insert(db)
                .await?;
            }
        }
    }

    for stale in existing_by_provider_id.into_values() {
        if !replace_all && !synced_provider_names.contains(resource_provider_kind(&stale.kind)) {
            continue;
        }
        agent_resource::Entity::delete_by_id(stale.id)
            .exec(db)
            .await?;
        let _ = remove_owner_avatar(db, "resource", stale.id).await;
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct ResourceActionRequest {
    pub action: String,
}

pub async fn virtual_resource_action(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id, resource_id)): Path<(i64, i64, String)>,
    Json(payload): Json<ResourceActionRequest>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::ResourcesControl,
    )
    .await?;

    let agent = agent::Entity::find()
        .filter(agent::Column::Id.eq(agent_id))
        .filter(agent::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    let resource = agent_resource::Entity::find()
        .filter(agent_resource::Column::AgentId.eq(agent_id))
        .filter(agent_resource::Column::ResourceId.eq(resource_id.clone()))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;

    let action = ResourceAction::parse(payload.action.trim()).ok_or_else(|| {
        ApiError::Validation("action must be one of: start, stop, restart".to_owned())
    })?;

    if !state.agent_hub.is_online(&agent_id).await {
        return Err(ApiError::Conflict("agent is offline".to_owned()));
    }
    if !state
        .agent_hub
        .send(
            &agent_id,
            &ServerToAgent::VirtualizationAction {
                action_id: next_id(),
                resource_id: resource.resource_id.clone(),
                action,
            },
        )
        .await
    {
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }

    audit(
        &state.db,
        Some(project_id),
        Some(auth_session.user.id),
        "agent.resource.action",
        Some(agent.id.to_string()),
        json!({
            "agent": agent.name,
            "resource_id": resource.resource_id,
            "resource": resource.name,
            "action": action.as_str(),
        }),
    )
    .await;

    Ok((
        axum::http::StatusCode::ACCEPTED,
        Json(json!({ "ok": true, "action": action.as_str() })),
    ))
}

async fn begin_docker_request(
    state: &AppState,
    agent_id: i64,
) -> ApiResult<(i64, oneshot::Receiver<DockerResponse>)> {
    let connection_id = state
        .agent_hub
        .connection_id(&agent_id)
        .await
        .ok_or_else(|| ApiError::Conflict("agent is offline".to_owned()))?;
    let request_id = next_id();
    let rx = state
        .docker_hub
        .register(request_id, agent_id, connection_id)
        .await;
    Ok((request_id, rx))
}

async fn await_docker_response(
    state: &AppState,
    request_id: i64,
    rx: oneshot::Receiver<DockerResponse>,
    timeout: std::time::Duration,
) -> ApiResult<DockerResponse> {
    match tokio::time::timeout(timeout, rx).await {
        Ok(Ok(DockerResponse::Failed(message))) => Err(ApiError::Upstream(message)),
        Ok(Ok(response)) => Ok(response),
        Ok(Err(_)) => {
            state.docker_hub.cancel(request_id).await;
            Err(ApiError::Upstream(
                "agent connection closed before replying".to_owned(),
            ))
        }
        Err(_) => {
            state.docker_hub.cancel(request_id).await;
            Err(ApiError::Upstream(
                "timed out waiting for the agent to reply".to_owned(),
            ))
        }
    }
}

async fn find_project_agent(
    state: &AppState,
    project_id: i64,
    agent_id: i64,
) -> ApiResult<agent::Model> {
    agent::Entity::find()
        .filter(agent::Column::Id.eq(agent_id))
        .filter(agent::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)
}

pub async fn list_docker_images(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::ResourcesRead,
    )
    .await?;
    let agent = find_project_agent(&state, project_id, agent_id).await?;
    if !agent_has_provider(&agent, "docker") {
        return Err(ApiError::Conflict("agent is not a Docker host".to_owned()));
    }
    let (request_id, rx) = begin_docker_request(&state, agent_id).await?;
    if !state
        .agent_hub
        .send(&agent_id, &ServerToAgent::DockerListImages { request_id })
        .await
    {
        state.docker_hub.cancel(request_id).await;
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }
    match await_docker_response(&state, request_id, rx, std::time::Duration::from_secs(30)).await? {
        DockerResponse::Images {
            success,
            message,
            images,
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            let images: Vec<Value> = images
                .into_iter()
                .map(|image| {
                    json!({
                        "id": image.id,
                        "tags": image.tags,
                        "size_bytes": image.size_bytes,
                    })
                })
                .collect();
            Ok(Json(json!({ "images": images })))
        }
        _ => Err(ApiError::Upstream("unexpected agent response".to_owned())),
    }
}

#[derive(Debug, Deserialize)]
pub struct DockerCreateContainerRequest {
    pub image: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub binds: Vec<String>,
    #[serde(default)]
    pub ports: Vec<String>,
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub command: Vec<String>,
}

fn clean_config_list(values: Vec<String>, max_len: usize) -> Vec<String> {
    values
        .into_iter()
        .map(|value| {
            value
                .trim()
                .chars()
                .filter(|c| !c.is_control() || *c == '\t')
                .take(max_len)
                .collect::<String>()
        })
        .filter(|value| !value.is_empty())
        .collect()
}

fn clean_container_config(
    config: managez_core::DockerContainerConfig,
) -> managez_core::DockerContainerConfig {
    managez_core::DockerContainerConfig {
        image: config
            .image
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(300)
            .collect(),
        name: config
            .name
            .map(|name| {
                name.trim()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(100)
                    .collect::<String>()
            })
            .filter(|name| !name.is_empty()),
        binds: clean_config_list(config.binds, 500),
        ports: clean_config_list(config.ports, 100),
        env: clean_config_list(config.env, 500),
        command: clean_config_list(config.command, 500),
    }
}

pub async fn create_docker_container(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
    Json(payload): Json<DockerCreateContainerRequest>,
) -> ApiResult<(axum::http::StatusCode, Json<Value>)> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::ResourcesControl,
    )
    .await?;
    let agent = find_project_agent(&state, project_id, agent_id).await?;
    if !agent_has_provider(&agent, "docker") {
        return Err(ApiError::Conflict("agent is not a Docker host".to_owned()));
    }
    let config = clean_container_config(managez_core::DockerContainerConfig {
        image: payload.image,
        name: payload.name,
        binds: payload.binds,
        ports: payload.ports,
        env: payload.env,
        command: payload.command,
    });
    if config.image.is_empty() {
        return Err(ApiError::Validation("an image is required".to_owned()));
    }
    let image = config.image.clone();
    let name = config.name.clone();

    let (request_id, rx) = begin_docker_request(&state, agent_id).await?;
    if !state
        .agent_hub
        .send(
            &agent_id,
            &ServerToAgent::DockerCreateContainer {
                request_id,
                image: config.image.clone(),
                name: config.name.clone(),
                binds: config.binds.clone(),
                ports: config.ports.clone(),
                env: config.env.clone(),
                command: config.command.clone(),
            },
        )
        .await
    {
        state.docker_hub.cancel(request_id).await;
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }
    match await_docker_response(&state, request_id, rx, std::time::Duration::from_secs(300)).await?
    {
        DockerResponse::Operation {
            success,
            message,
            resource_id,
            ..
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            audit(
                &state.db,
                Some(project_id),
                Some(auth_session.user.id),
                "docker.container.create",
                Some(agent.id.to_string()),
                json!({
                    "agent": agent.name,
                    "image": image,
                    "name": name,
                    "container_id": resource_id,
                }),
            )
            .await;
            Ok((
                axum::http::StatusCode::CREATED,
                Json(json!({
                    "ok": true,
                    "message": message,
                    "container_id": resource_id,
                })),
            ))
        }
        _ => Err(ApiError::Upstream("unexpected agent response".to_owned())),
    }
}

#[derive(Debug, Deserialize)]
pub struct DockerLogsQuery {
    #[serde(default)]
    pub tail: Option<u32>,
}

pub async fn docker_container_logs(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id, resource_id)): Path<(i64, i64, String)>,
    Query(query): Query<DockerLogsQuery>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::ResourcesLogsRead,
    )
    .await?;
    let agent = find_project_agent(&state, project_id, agent_id).await?;
    if !agent_has_provider(&agent, "docker") {
        return Err(ApiError::Conflict("agent is not a Docker host".to_owned()));
    }
    let resource = agent_resource::Entity::find()
        .filter(agent_resource::Column::AgentId.eq(agent_id))
        .filter(agent_resource::Column::ResourceId.eq(resource_id.clone()))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    if resource.kind != "container" {
        return Err(ApiError::Conflict(
            "logs are only available for Docker containers".to_owned(),
        ));
    }
    let tail = query.tail.unwrap_or(200).clamp(1, 2000);
    let (request_id, rx) = begin_docker_request(&state, agent_id).await?;
    if !state
        .agent_hub
        .send(
            &agent_id,
            &ServerToAgent::DockerGetLogs {
                request_id,
                resource_id: resource_id.clone(),
                tail,
            },
        )
        .await
    {
        state.docker_hub.cancel(request_id).await;
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }
    match await_docker_response(&state, request_id, rx, std::time::Duration::from_secs(30)).await? {
        DockerResponse::Logs {
            success,
            message,
            logs,
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            Ok(Json(json!({ "logs": logs })))
        }
        _ => Err(ApiError::Upstream("unexpected agent response".to_owned())),
    }
}

pub async fn remove_docker_container(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id, resource_id)): Path<(i64, i64, String)>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::ResourcesControl,
    )
    .await?;
    let agent = find_project_agent(&state, project_id, agent_id).await?;
    if !agent_has_provider(&agent, "docker") {
        return Err(ApiError::Conflict("agent is not a Docker host".to_owned()));
    }
    let resource = agent_resource::Entity::find()
        .filter(agent_resource::Column::AgentId.eq(agent_id))
        .filter(agent_resource::Column::ResourceId.eq(resource_id.clone()))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    if resource.kind != "container" {
        return Err(ApiError::Conflict(
            "only Docker containers can be removed this way".to_owned(),
        ));
    }
    let (request_id, rx) = begin_docker_request(&state, agent_id).await?;
    if !state
        .agent_hub
        .send(
            &agent_id,
            &ServerToAgent::DockerRemoveContainer {
                request_id,
                resource_id: resource_id.clone(),
                force: true,
            },
        )
        .await
    {
        state.docker_hub.cancel(request_id).await;
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }
    match await_docker_response(&state, request_id, rx, std::time::Duration::from_secs(45)).await? {
        DockerResponse::Operation {
            success, message, ..
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            audit(
                &state.db,
                Some(project_id),
                Some(auth_session.user.id),
                "docker.container.remove",
                Some(agent.id.to_string()),
                json!({
                    "agent": agent.name,
                    "resource_id": resource_id,
                    "resource": resource.display_name.as_deref().unwrap_or(&resource.name),
                }),
            )
            .await;
            Ok(Json(json!({ "ok": true, "message": message })))
        }
        _ => Err(ApiError::Upstream("unexpected agent response".to_owned())),
    }
}

pub async fn inspect_docker_container(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id, resource_id)): Path<(i64, i64, String)>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::ResourcesRead,
    )
    .await?;
    let agent = find_project_agent(&state, project_id, agent_id).await?;
    if !agent_has_provider(&agent, "docker") {
        return Err(ApiError::Conflict("agent is not a Docker host".to_owned()));
    }
    let resource = agent_resource::Entity::find()
        .filter(agent_resource::Column::AgentId.eq(agent_id))
        .filter(agent_resource::Column::ResourceId.eq(resource_id.clone()))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    if resource.kind != "container" {
        return Err(ApiError::Conflict(
            "only Docker containers can be configured".to_owned(),
        ));
    }
    let (request_id, rx) = begin_docker_request(&state, agent_id).await?;
    if !state
        .agent_hub
        .send(
            &agent_id,
            &ServerToAgent::DockerInspectContainer {
                request_id,
                resource_id,
            },
        )
        .await
    {
        state.docker_hub.cancel(request_id).await;
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }
    match await_docker_response(&state, request_id, rx, std::time::Duration::from_secs(20)).await? {
        DockerResponse::Inspect {
            success,
            message,
            config,
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            let config = config.ok_or_else(|| {
                ApiError::Upstream("agent returned no container config".to_owned())
            })?;
            Ok(Json(
                serde_json::to_value(config).map_err(|err| ApiError::Upstream(err.to_string()))?,
            ))
        }
        _ => Err(ApiError::Upstream("unexpected agent response".to_owned())),
    }
}

pub async fn update_docker_container(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id, resource_id)): Path<(i64, i64, String)>,
    Json(payload): Json<managez_core::DockerContainerConfig>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::ResourcesControl,
    )
    .await?;
    let agent = find_project_agent(&state, project_id, agent_id).await?;
    if !agent_has_provider(&agent, "docker") {
        return Err(ApiError::Conflict("agent is not a Docker host".to_owned()));
    }
    let old_resource = agent_resource::Entity::find()
        .filter(agent_resource::Column::AgentId.eq(agent_id))
        .filter(agent_resource::Column::ResourceId.eq(resource_id.clone()))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    if old_resource.kind != "container" {
        return Err(ApiError::Conflict(
            "only Docker containers can be configured".to_owned(),
        ));
    }
    let config = clean_container_config(payload);
    if config.image.is_empty() {
        return Err(ApiError::Validation("an image is required".to_owned()));
    }
    let (request_id, rx) = begin_docker_request(&state, agent_id).await?;
    if !state
        .agent_hub
        .send(
            &agent_id,
            &ServerToAgent::DockerUpdateContainer {
                request_id,
                resource_id: resource_id.clone(),
                config: config.clone(),
            },
        )
        .await
    {
        state.docker_hub.cancel(request_id).await;
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }
    match await_docker_response(&state, request_id, rx, std::time::Duration::from_secs(300)).await?
    {
        DockerResponse::Operation {
            success,
            message,
            resource_id: new_id,
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            let mut snowflake_id = old_resource.id;
            if let Some(new_id) = new_id.as_deref().filter(|id| *id != resource_id) {
                if let Some(mut replacement) = agent_resource::Entity::find()
                    .filter(agent_resource::Column::AgentId.eq(agent_id))
                    .filter(agent_resource::Column::ResourceId.eq(new_id.to_owned()))
                    .one(&state.db)
                    .await?
                {
                    let replacement_id = replacement.id;
                    agent_resource::Entity::delete_by_id(replacement_id)
                        .exec(&state.db)
                        .await?;
                    let _ = remove_owner_avatar(&state.db, "resource", replacement_id).await;
                    replacement.id = old_resource.id;
                    replacement.display_name = old_resource.display_name.clone();
                    agent_resource::ActiveModel {
                        id: Set(replacement.id),
                        agent_id: Set(replacement.agent_id),
                        resource_id: Set(replacement.resource_id),
                        name: Set(replacement.name),
                        display_name: Set(replacement.display_name),
                        kind: Set(replacement.kind),
                        state: Set(replacement.state),
                        status: Set(replacement.status),
                        cpu_percent: Set(replacement.cpu_percent),
                        memory_used_bytes: Set(replacement.memory_used_bytes),
                        memory_total_bytes: Set(replacement.memory_total_bytes),
                        disk_used_bytes: Set(replacement.disk_used_bytes),
                        disk_total_bytes: Set(replacement.disk_total_bytes),
                        uptime_seconds: Set(replacement.uptime_seconds),
                        node: Set(replacement.node),
                        image: Set(replacement.image),
                        vmid: Set(replacement.vmid),
                        ports: Set(replacement.ports),
                        updated_at: Set(replacement.updated_at),
                    }
                    .insert(&state.db)
                    .await?;
                    snowflake_id = old_resource.id;
                }
            }
            audit(
                &state.db,
                Some(project_id),
                Some(auth_session.user.id),
                "docker.container.update",
                Some(agent.id.to_string()),
                json!({
                    "agent": agent.name,
                    "resource_id": resource_id,
                    "container_id": new_id,
                    "image": config.image,
                }),
            )
            .await;
            Ok(Json(json!({
                "ok": true,
                "message": message,
                "resource_id": new_id,
                "id": snowflake_id.to_string(),
            })))
        }
        _ => Err(ApiError::Upstream("unexpected agent response".to_owned())),
    }
}

#[derive(Debug, Deserialize)]
pub struct FilePathQuery {
    pub path: String,
    #[serde(default)]
    pub resource_id: Option<String>,
}

async fn check_file_resource(
    state: &AppState,
    agent_id: i64,
    resource_id: Option<&str>,
) -> ApiResult<()> {
    let Some(resource_id) = resource_id.map(str::trim).filter(|id| !id.is_empty()) else {
        return Ok(());
    };
    let resource = agent_resource::Entity::find()
        .filter(agent_resource::Column::AgentId.eq(agent_id))
        .filter(agent_resource::Column::ResourceId.eq(resource_id.to_owned()))
        .one(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    if resource.kind != "container" && resource.kind != "lxc" {
        return Err(ApiError::Conflict(
            "files are only available for Docker containers, Proxmox LXC containers, and the host"
                .to_owned(),
        ));
    }
    Ok(())
}

async fn begin_file_request(
    state: &AppState,
    agent_id: i64,
) -> ApiResult<(i64, oneshot::Receiver<FileResponse>)> {
    let connection_id = state
        .agent_hub
        .connection_id(&agent_id)
        .await
        .ok_or_else(|| ApiError::Conflict("agent is offline".to_owned()))?;
    let request_id = next_id();
    let rx = state
        .file_hub
        .register(request_id, agent_id, connection_id)
        .await;
    Ok((request_id, rx))
}

async fn await_file_response(
    state: &AppState,
    request_id: i64,
    rx: oneshot::Receiver<FileResponse>,
) -> ApiResult<FileResponse> {
    match tokio::time::timeout(std::time::Duration::from_secs(30), rx).await {
        Ok(Ok(FileResponse::Failed(message))) => Err(ApiError::Upstream(message)),
        Ok(Ok(response)) => Ok(response),
        Ok(Err(_)) => {
            state.file_hub.cancel(request_id).await;
            Err(ApiError::Upstream(
                "agent connection closed before replying".to_owned(),
            ))
        }
        Err(_) => {
            state.file_hub.cancel(request_id).await;
            Err(ApiError::Upstream(
                "timed out waiting for the agent to reply".to_owned(),
            ))
        }
    }
}

pub async fn file_list(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
    Query(query): Query<FilePathQuery>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::FilesRead,
    )
    .await?;
    let agent = find_project_agent(&state, project_id, agent_id).await?;
    check_file_resource(&state, agent.id, query.resource_id.as_deref()).await?;
    let (request_id, rx) = begin_file_request(&state, agent.id).await?;
    if !state
        .agent_hub
        .send(
            &agent.id,
            &ServerToAgent::FileList {
                request_id,
                resource_id: query.resource_id,
                path: query.path,
            },
        )
        .await
    {
        state.file_hub.cancel(request_id).await;
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }
    match await_file_response(&state, request_id, rx).await? {
        FileResponse::Entries {
            success,
            message,
            entries,
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            Ok(Json(json!({ "entries": entries })))
        }
        FileResponse::Content {
            success, message, ..
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            Err(ApiError::Upstream("unexpected agent response".to_owned()))
        }
        FileResponse::Failed(message) => Err(ApiError::Upstream(message)),
    }
}

pub async fn file_read(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
    Query(query): Query<FilePathQuery>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::FilesRead,
    )
    .await?;
    let agent = find_project_agent(&state, project_id, agent_id).await?;
    check_file_resource(&state, agent.id, query.resource_id.as_deref()).await?;
    let (request_id, rx) = begin_file_request(&state, agent.id).await?;
    if !state
        .agent_hub
        .send(
            &agent.id,
            &ServerToAgent::FileRead {
                request_id,
                resource_id: query.resource_id,
                path: query.path,
            },
        )
        .await
    {
        state.file_hub.cancel(request_id).await;
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }
    match await_file_response(&state, request_id, rx).await? {
        FileResponse::Content {
            success,
            message,
            content,
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            Ok(Json(json!({ "content": content })))
        }
        FileResponse::Entries {
            success, message, ..
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            Err(ApiError::Upstream("unexpected agent response".to_owned()))
        }
        FileResponse::Failed(message) => Err(ApiError::Upstream(message)),
    }
}

#[derive(Debug, Deserialize)]
pub struct FileWriteRequest {
    pub path: String,
    pub content: String,
    #[serde(default)]
    pub resource_id: Option<String>,
}

pub async fn file_write(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
    Json(payload): Json<FileWriteRequest>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::FilesWrite,
    )
    .await?;
    let agent = find_project_agent(&state, project_id, agent_id).await?;
    check_file_resource(&state, agent.id, payload.resource_id.as_deref()).await?;
    let (request_id, rx) = begin_file_request(&state, agent.id).await?;
    if !state
        .agent_hub
        .send(
            &agent.id,
            &ServerToAgent::FileWrite {
                request_id,
                resource_id: payload.resource_id,
                path: payload.path,
                content: payload.content,
            },
        )
        .await
    {
        state.file_hub.cancel(request_id).await;
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }
    match await_file_response(&state, request_id, rx).await? {
        FileResponse::Entries {
            success, message, ..
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            Ok(Json(json!({ "ok": true })))
        }
        FileResponse::Content {
            success, message, ..
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            Ok(Json(json!({ "ok": true })))
        }
        FileResponse::Failed(message) => Err(ApiError::Upstream(message)),
    }
}

#[derive(Debug, Deserialize)]
pub struct FileCreateRequest {
    pub path: String,
    #[serde(default)]
    pub directory: bool,
    #[serde(default)]
    pub resource_id: Option<String>,
}

pub async fn file_create(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
    Json(payload): Json<FileCreateRequest>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::FilesWrite,
    )
    .await?;
    let agent = find_project_agent(&state, project_id, agent_id).await?;
    check_file_resource(&state, agent.id, payload.resource_id.as_deref()).await?;
    let (request_id, rx) = begin_file_request(&state, agent.id).await?;
    if !state
        .agent_hub
        .send(
            &agent.id,
            &ServerToAgent::FileCreate {
                request_id,
                resource_id: payload.resource_id,
                path: payload.path,
                directory: payload.directory,
            },
        )
        .await
    {
        state.file_hub.cancel(request_id).await;
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }
    match await_file_response(&state, request_id, rx).await? {
        FileResponse::Entries {
            success, message, ..
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            Ok(Json(json!({ "ok": true })))
        }
        FileResponse::Content {
            success, message, ..
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            Ok(Json(json!({ "ok": true })))
        }
        FileResponse::Failed(message) => Err(ApiError::Upstream(message)),
    }
}

#[derive(Debug, Deserialize)]
pub struct FileDeleteRequest {
    pub path: String,
    #[serde(default)]
    pub resource_id: Option<String>,
}

pub async fn file_delete(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
    Json(payload): Json<FileDeleteRequest>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::FilesWrite,
    )
    .await?;
    let agent = find_project_agent(&state, project_id, agent_id).await?;
    check_file_resource(&state, agent.id, payload.resource_id.as_deref()).await?;
    let (request_id, rx) = begin_file_request(&state, agent.id).await?;
    if !state
        .agent_hub
        .send(
            &agent.id,
            &ServerToAgent::FileDelete {
                request_id,
                resource_id: payload.resource_id,
                path: payload.path,
            },
        )
        .await
    {
        state.file_hub.cancel(request_id).await;
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }
    match await_file_response(&state, request_id, rx).await? {
        FileResponse::Entries {
            success, message, ..
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            Ok(Json(json!({ "ok": true })))
        }
        FileResponse::Content {
            success, message, ..
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            Ok(Json(json!({ "ok": true })))
        }
        FileResponse::Failed(message) => Err(ApiError::Upstream(message)),
    }
}

#[derive(Debug, Deserialize)]
pub struct FileTransferRequest {
    pub from_path: String,
    pub to_path: String,
    #[serde(default)]
    pub copy: bool,
    #[serde(default)]
    pub resource_id: Option<String>,
}

pub async fn file_transfer(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Path((project_id, agent_id)): Path<(i64, i64)>,
    Json(payload): Json<FileTransferRequest>,
) -> ApiResult<Json<Value>> {
    require_permission(
        &state.db,
        project_id,
        auth_session.user.id,
        Permission::FilesWrite,
    )
    .await?;
    let agent = find_project_agent(&state, project_id, agent_id).await?;
    check_file_resource(&state, agent.id, payload.resource_id.as_deref()).await?;
    let (request_id, rx) = begin_file_request(&state, agent.id).await?;
    if !state
        .agent_hub
        .send(
            &agent.id,
            &ServerToAgent::FileTransfer {
                request_id,
                resource_id: payload.resource_id,
                from_path: payload.from_path,
                to_path: payload.to_path,
                copy: payload.copy,
            },
        )
        .await
    {
        state.file_hub.cancel(request_id).await;
        return Err(ApiError::Conflict("agent is not connected".to_owned()));
    }
    match await_file_response(&state, request_id, rx).await? {
        FileResponse::Entries {
            success, message, ..
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            Ok(Json(json!({ "ok": true })))
        }
        FileResponse::Content {
            success, message, ..
        } => {
            if !success {
                return Err(ApiError::Upstream(message));
            }
            Ok(Json(json!({ "ok": true })))
        }
        FileResponse::Failed(message) => Err(ApiError::Upstream(message)),
    }
}

pub async fn install_script(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let base = request_base_url(&state, &headers);
    let script = render_server_url(
        include_str!("../../../../scripts/install-agent.sh"),
        &base,
        false,
    );
    (
        [(header::CONTENT_TYPE, "text/x-shellscript; charset=utf-8")],
        script,
    )
        .into_response()
}

pub async fn uninstall_script() -> Response {
    (
        [(header::CONTENT_TYPE, "text/x-shellscript; charset=utf-8")],
        include_str!("../../../../scripts/uninstall-agent.sh"),
    )
        .into_response()
}

pub async fn install_script_windows(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let base = request_base_url(&state, &headers);
    let script = render_server_url(
        include_str!("../../../../scripts/install-agent.ps1"),
        &base,
        true,
    );
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        script,
    )
        .into_response()
}

pub async fn agent_source_archive() -> Response {
    let bytes: &'static [u8] = include_bytes!(concat!(env!("OUT_DIR"), "/agent-source.zip"));
    (
        [
            (header::CONTENT_TYPE, "application/zip"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"managez-agent-source.zip\"",
            ),
        ],
        bytes,
    )
        .into_response()
}

pub async fn uninstall_script_windows() -> Response {
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        include_str!("../../../../scripts/uninstall-agent.ps1"),
    )
        .into_response()
}

fn agent_target_filename(target: &str) -> Option<String> {
    AGENT_TARGETS
        .iter()
        .any(|(known, _)| *known == target)
        .then(|| format!("managez-agent-{target}"))
}

/// Returns the agent version matching the server for a binary target.
/// Launchers call this on every start so they can download or build the
/// matching agent binary whenever the server is updated. The server does not
/// need to ship prebuilt binaries for this endpoint to answer.
pub async fn agent_binary_version(Path(target): Path<String>) -> ApiResult<Response> {
    agent_target_filename(&target).ok_or(ApiError::NotFound)?;

    Ok((
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        managez_core::BUILD_VERSION,
    )
        .into_response())
}
