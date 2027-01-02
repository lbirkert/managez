//! Docker container management and inspection endpoints.

use super::*;

pub(super) async fn begin_docker_request(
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

pub(super) async fn await_docker_response(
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

pub(super) async fn find_project_agent(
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

pub(super) fn clean_config_list(values: Vec<String>, max_len: usize) -> Vec<String> {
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

pub(super) fn clean_container_config(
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
