//! Machine terminal and VNC WebSocket handlers.

use super::*;

#[derive(Debug, Deserialize)]
pub struct TerminalQuery {
    #[serde(default = "default_terminal_cols")]
    pub cols: u16,
    #[serde(default = "default_terminal_rows")]
    pub rows: u16,
}

pub(super) fn default_terminal_cols() -> u16 {
    120
}

pub(super) fn default_terminal_rows() -> u16 {
    32
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum TerminalClientMessage {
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

pub(super) async fn connect_terminal_inner(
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

pub(super) async fn handle_terminal_socket(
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

pub(super) async fn connect_vnc_inner(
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

pub(super) async fn handle_vnc_socket(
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
