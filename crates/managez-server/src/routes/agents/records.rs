//! Heartbeat persistence, metrics, actions, and serializers.

use super::*;

pub(super) async fn record_status(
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

pub(super) async fn record_update_status(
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

pub(super) async fn record_heartbeat(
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

pub(super) async fn resource_json(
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

pub(super) fn truncate_field(raw: &str, max_len: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(max_len)
        .collect()
}

pub(super) fn host_info_json(info: &HostInfo) -> Value {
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

pub(super) fn virtualization_info_json(info: &[VirtualizationInfoField]) -> Value {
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

pub(super) fn resource_provider_kind(kind: &str) -> &'static str {
    match kind {
        "container" => "docker",
        "lxc" | "vm" => "proxmox",
        _ => "",
    }
}

pub(super) fn normalized_provider(
    snapshot: &VirtualizationSnapshot,
) -> Option<VirtualizationProvider> {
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

pub(super) fn agent_has_provider(agent: &agent::Model, provider: &str) -> bool {
    stored_providers(agent)
        .iter()
        .any(|entry| entry.provider == provider)
}

pub(super) fn stored_providers(agent: &agent::Model) -> Vec<VirtualizationProvider> {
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

pub(super) async fn sync_virtualization(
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
