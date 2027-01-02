//! Machine file browser API (host, Docker containers, Proxmox LXC).

use super::*;

#[derive(Debug, Deserialize)]
pub struct FilePathQuery {
    pub path: String,
    #[serde(default)]
    pub resource_id: Option<String>,
}

pub(super) async fn check_file_resource(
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
