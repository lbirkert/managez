//! Agent WebSocket connection loop, protocol dispatch, and heartbeat/update handling.

use super::*;

pub(super) async fn run_connection(config: &AgentConfig, origin: &update::RunOrigin) -> Result<()> {
    let base = config.server_url.trim_end_matches('/');
    let ws_base = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        bail!("server_url must start with http:// or https://");
    };
    let url = format!("{ws_base}/api/agent/connect/{}", config.agent_id);

    let mut request = url
        .as_str()
        .into_client_request()
        .context("invalid websocket URL")?;
    request.headers_mut().insert(
        "x-managez-agent-token",
        tokio_tungstenite::tungstenite::http::HeaderValue::from_str(&config.agent_token)
            .context("invalid agent token")?,
    );

    let (socket, _) = tokio_tungstenite::connect_async(request)
        .await
        .context("websocket connection failed")?;
    tracing::info!(server = %config.server_url, "connected to server");

    let (mut sink, mut stream) = socket.split();
    let mut collector = MetricsCollector::new()?;
    let host_info = hostinfo::collect();
    let interval_secs = config.heartbeat_interval_seconds.max(5);

    let (event_tx, mut event_rx) = tokio::sync::mpsc::unbounded_channel::<AgentToServer>();
    let virtualization = VirtualizationManager::new();
    let update_in_progress = Arc::new(AtomicBool::new(false));
    let heartbeat_tx = event_tx.clone();
    let heartbeat_virtualization = virtualization.clone();
    let heartbeat_task = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            let metrics = collector.collect().await;
            let virtualization_snapshots = heartbeat_virtualization.collect_all().await;
            let (network_devices, network_services) = hostinfo::collect_network();
            let mut network_host_info = host_info.clone();
            network_host_info.network_devices = network_devices;
            network_host_info.network_services = network_services;
            let message = AgentToServer::Heartbeat {
                protocol_version: AGENT_PROTOCOL_VERSION,
                agent_version: managez_core::BUILD_VERSION.to_owned(),
                uptime_seconds: sysinfo::System::uptime().unwrap_or(0),
                metrics,
                virtualization: virtualization_snapshots.first().cloned(),
                virtualizations: virtualization_snapshots,
                host_info: Some(network_host_info),
            };
            if heartbeat_tx.send(message).is_err() {
                break;
            }
        }
    });
    let _heartbeat_guard = AbortOnDrop(heartbeat_task);
    let mut terminals = TerminalManager::new(event_tx.clone());
    let mut vnc = VncManager::new(
        event_tx.clone(),
        config.vnc_target.clone(),
        config.vnc_auto,
        config.vnc_password.clone(),
        virtualization.clone(),
    );

    loop {
        tokio::select! {
            event = event_rx.recv() => {
                let Some(message) = event else { continue; };
                let text = serde_json::to_string(&message)?;
                sink.send(Message::Text(text.into()))
                    .await
                    .context("failed to send agent event")?;
            }
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        match serde_json::from_str::<ServerToAgent>(&text) {
                            Ok(ServerToAgent::Connected {
                                protocol_version,
                                heartbeat_interval_seconds,
                                server_version,
                            }) => {
                                let own_version = managez_core::BUILD_VERSION;
                                if !server_version.is_empty() && server_version != own_version {
                                    tracing::info!(
                                        %server_version,
                                        own_version,
                                        "server version differs; updating agent automatically"
                                    );
                                    start_agent_update(
                                        config,
                                        origin,
                                        &event_tx,
                                        &update_in_progress,
                                        server_version,
                                    );
                                }
                                tracing::debug!(
                                    protocol_version,
                                    heartbeat_interval_seconds,
                                    "server welcomed agent"
                                );
                            }
                            Ok(ServerToAgent::HeartbeatAck) => {
                                tracing::trace!("heartbeat acknowledged");
                            }
                            Ok(ServerToAgent::TerminalOpen {
                                session_id,
                                cols,
                                rows,
                                resource_id,
                            }) => {
                                let command = match resource_id.as_deref() {
                                    Some(resource_id) => match virtualization.shell_command(resource_id).await {
                                        Ok(command) => Some(command),
                                        Err(err) => {
                                            tracing::warn!(%session_id, %resource_id, error = %err, "failed to resolve resource console");
                                            let _ = event_tx.send(AgentToServer::TerminalClosed {
                                                session_id,
                                                reason: Some(err),
                                            });
                                            continue;
                                        }
                                    },
                                    None => None,
                                };
                                if let Err(err) = terminals.open(session_id, cols, rows, command) {
                                    tracing::warn!(%session_id, error = %err, "failed to open terminal");
                                    let _ = event_tx.send(AgentToServer::TerminalClosed {
                                        session_id,
                                        reason: Some(err.to_string()),
                                    });
                                }
                            }
                            Ok(ServerToAgent::TerminalInput { session_id, data }) => {
                                terminals.input(session_id, &data);
                            }
                            Ok(ServerToAgent::TerminalResize {
                                session_id,
                                cols,
                                rows,
                            }) => {
                                terminals.resize(session_id, cols, rows);
                            }
                            Ok(ServerToAgent::TerminalClose { session_id }) => {
                                terminals.close(&session_id);
                            }
                            Ok(ServerToAgent::VncOpen {
                                session_id,
                                resource_id,
                            }) => {
                                if let Err(err) = vnc.open(session_id, resource_id) {
                                    tracing::warn!(%session_id, error = %err, "failed to open VNC session");
                                    let _ = event_tx.send(AgentToServer::VncClosed {
                                        session_id,
                                        reason: Some(err.to_string()),
                                    });
                                }
                            }
                            Ok(ServerToAgent::VncInput { session_id, data }) => {
                                vnc.input(session_id, &data);
                            }
                            Ok(ServerToAgent::VncClose { session_id }) => {
                                vnc.close(&session_id);
                            }
                            Ok(ServerToAgent::Action { action }) => {
                                let result = power::request(action);
                                let message = match result {
                                    Ok(()) => format!("{} requested", action.as_str()),
                                    Err(err) => err,
                                };
                                let _ = event_tx.send(AgentToServer::ActionResult {
                                    action,
                                    success: message.ends_with("requested"),
                                    message,
                                });
                            }
                            Ok(ServerToAgent::VirtualizationAction {
                                action_id,
                                resource_id,
                                action,
                            }) => {
                                let virtualization = virtualization.clone();
                                let event_tx = event_tx.clone();
                                tokio::spawn(async move {
                                    let result = virtualization.perform_action(&resource_id, action).await;
                                    let (success, message, snapshot) = match result {
                                        Ok(snapshot) => (
                                            true,
                                            format!("{} requested", action.as_str()),
                                            snapshot,
                                        ),
                                        Err(err) => (false, err, None),
                                    };
                                    let _ = event_tx.send(AgentToServer::VirtualizationActionResult {
                                        action_id,
                                        resource_id,
                                        action,
                                        success,
                                        message,
                                        snapshots: snapshot.clone().into_iter().collect(),
                                        snapshot,
                                    });
                                });
                            }
                            Ok(ServerToAgent::DockerListImages { request_id }) => {
                                let virtualization = virtualization.clone();
                                let event_tx = event_tx.clone();
                                tokio::spawn(async move {
                                    let (success, message, images) =
                                        match virtualization.list_docker_images().await {
                                            Ok(images) => (true, String::new(), images),
                                            Err(err) => (false, err, Vec::new()),
                                        };
                                    let _ = event_tx.send(AgentToServer::DockerImages {
                                        request_id,
                                        success,
                                        message,
                                        images,
                                    });
                                });
                            }
                            Ok(ServerToAgent::DockerCreateContainer {
                                request_id,
                                image,
                                name,
                                binds,
                                ports,
                                env,
                                command,
                            }) => {
                                let virtualization = virtualization.clone();
                                let event_tx = event_tx.clone();
                                let config = managez_core::DockerContainerConfig {
                                    image,
                                    name,
                                    binds,
                                    ports,
                                    env,
                                    command,
                                };
                                tokio::spawn(async move {
                                    match virtualization
                                        .create_docker_container(&config)
                                        .await
                                    {
                                        Ok((resource_id, snapshot)) => {
                                            let _ = event_tx.send(AgentToServer::DockerOperation {
                                                request_id,
                                                success: true,
                                                message: "container created".to_owned(),
                                                resource_id: Some(resource_id),
                                                snapshots: snapshot.clone().into_iter().collect(),
                                                snapshot,
                                            });
                                        }
                                        Err(err) => {
                                            let _ = event_tx.send(AgentToServer::DockerOperation {
                                                request_id,
                                                success: false,
                                                message: err,
                                                resource_id: None,
                                                snapshots: Vec::new(),
                                                snapshot: None,
                                            });
                                        }
                                    }
                                });
                            }
                            Ok(ServerToAgent::DockerInspectContainer {
                                request_id,
                                resource_id,
                            }) => {
                                let virtualization = virtualization.clone();
                                let event_tx = event_tx.clone();
                                tokio::spawn(async move {
                                    match virtualization
                                        .inspect_docker_container(&resource_id)
                                        .await
                                    {
                                        Ok(config) => {
                                            let _ = event_tx.send(AgentToServer::DockerInspect {
                                                request_id,
                                                success: true,
                                                message: String::new(),
                                                config: Some(config),
                                            });
                                        }
                                        Err(err) => {
                                            let _ = event_tx.send(AgentToServer::DockerInspect {
                                                request_id,
                                                success: false,
                                                message: err,
                                                config: None,
                                            });
                                        }
                                    }
                                });
                            }
                            Ok(ServerToAgent::DockerUpdateContainer {
                                request_id,
                                resource_id,
                                config,
                            }) => {
                                let virtualization = virtualization.clone();
                                let event_tx = event_tx.clone();
                                tokio::spawn(async move {
                                    match virtualization
                                        .update_docker_container(&resource_id, &config)
                                        .await
                                    {
                                        Ok((new_id, snapshot)) => {
                                            let _ = event_tx.send(AgentToServer::DockerOperation {
                                                request_id,
                                                success: true,
                                                message: "container updated".to_owned(),
                                                resource_id: Some(new_id),
                                                snapshots: snapshot.clone().into_iter().collect(),
                                                snapshot,
                                            });
                                        }
                                        Err(err) => {
                                            let _ = event_tx.send(AgentToServer::DockerOperation {
                                                request_id,
                                                success: false,
                                                message: err,
                                                resource_id: None,
                                                snapshots: Vec::new(),
                                                snapshot: None,
                                            });
                                        }
                                    }
                                });
                            }
                            Ok(ServerToAgent::FileList {
                                request_id,
                                resource_id,
                                path,
                            }) => {
                                let virtualization = virtualization.clone();
                                let event_tx = event_tx.clone();
                                tokio::spawn(async move {
                                    match virtualization
                                        .file_list(resource_id.as_deref(), &path)
                                        .await
                                    {
                                        Ok(entries) => {
                                            let _ = event_tx.send(AgentToServer::FileResponse {
                                                request_id,
                                                success: true,
                                                message: String::new(),
                                                entries,
                                                content: None,
                                            });
                                        }
                                        Err(err) => {
                                            let _ = event_tx.send(AgentToServer::FileResponse {
                                                request_id,
                                                success: false,
                                                message: err,
                                                entries: Vec::new(),
                                                content: None,
                                            });
                                        }
                                    }
                                });
                            }
                            Ok(ServerToAgent::FileRead {
                                request_id,
                                resource_id,
                                path,
                            }) => {
                                let virtualization = virtualization.clone();
                                let event_tx = event_tx.clone();
                                tokio::spawn(async move {
                                    match virtualization
                                        .file_read(resource_id.as_deref(), &path)
                                        .await
                                    {
                                        Ok(content) => {
                                            let _ = event_tx.send(AgentToServer::FileResponse {
                                                request_id,
                                                success: true,
                                                message: String::new(),
                                                entries: Vec::new(),
                                                content: Some(content),
                                            });
                                        }
                                        Err(err) => {
                                            let _ = event_tx.send(AgentToServer::FileResponse {
                                                request_id,
                                                success: false,
                                                message: err,
                                                entries: Vec::new(),
                                                content: None,
                                            });
                                        }
                                    }
                                });
                            }
                            Ok(ServerToAgent::FileWrite {
                                request_id,
                                resource_id,
                                path,
                                content,
                            }) => {
                                let virtualization = virtualization.clone();
                                let event_tx = event_tx.clone();
                                tokio::spawn(async move {
                                    let result = virtualization
                                        .file_write(resource_id.as_deref(), &path, &content)
                                        .await;
                                    send_file_result(
                                        &event_tx,
                                        request_id,
                                        result,
                                    );
                                });
                            }
                            Ok(ServerToAgent::FileCreate {
                                request_id,
                                resource_id,
                                path,
                                directory,
                            }) => {
                                let virtualization = virtualization.clone();
                                let event_tx = event_tx.clone();
                                tokio::spawn(async move {
                                    let result = virtualization
                                        .file_create(resource_id.as_deref(), &path, directory)
                                        .await;
                                    send_file_result(&event_tx, request_id, result);
                                });
                            }
                            Ok(ServerToAgent::FileDelete {
                                request_id,
                                resource_id,
                                path,
                            }) => {
                                let virtualization = virtualization.clone();
                                let event_tx = event_tx.clone();
                                tokio::spawn(async move {
                                    let result = virtualization
                                        .file_delete(resource_id.as_deref(), &path)
                                        .await;
                                    send_file_result(&event_tx, request_id, result);
                                });
                            }
                            Ok(ServerToAgent::FileTransfer {
                                request_id,
                                resource_id,
                                from_path,
                                to_path,
                                copy,
                            }) => {
                                let virtualization = virtualization.clone();
                                let event_tx = event_tx.clone();
                                tokio::spawn(async move {
                                    let result = virtualization
                                        .file_transfer(
                                            resource_id.as_deref(),
                                            &from_path,
                                            &to_path,
                                            copy,
                                        )
                                        .await;
                                    send_file_result(&event_tx, request_id, result);
                                });
                            }
                            Ok(ServerToAgent::DockerGetLogs {
                                request_id,
                                resource_id,
                                tail,
                            }) => {
                                let virtualization = virtualization.clone();
                                let event_tx = event_tx.clone();
                                tokio::spawn(async move {
                                    match virtualization.docker_logs(&resource_id, tail.max(1)).await {
                                        Ok(logs) => {
                                            let _ = event_tx.send(AgentToServer::DockerLogs {
                                                request_id,
                                                success: true,
                                                message: String::new(),
                                                logs,
                                            });
                                        }
                                        Err(err) => {
                                            let _ = event_tx.send(AgentToServer::DockerLogs {
                                                request_id,
                                                success: false,
                                                message: err,
                                                logs: String::new(),
                                            });
                                        }
                                    }
                                });
                            }
                            Ok(ServerToAgent::DockerRemoveContainer {
                                request_id,
                                resource_id,
                                force,
                            }) => {
                                let virtualization = virtualization.clone();
                                let event_tx = event_tx.clone();
                                tokio::spawn(async move {
                                    match virtualization
                                        .remove_docker_container(&resource_id, force)
                                        .await
                                    {
                                        Ok(snapshot) => {
                                            let _ = event_tx.send(AgentToServer::DockerOperation {
                                                request_id,
                                                success: true,
                                                message: "container removed".to_owned(),
                                                resource_id: Some(resource_id),
                                                snapshots: snapshot.clone().into_iter().collect(),
                                                snapshot,
                                            });
                                        }
                                        Err(err) => {
                                            let _ = event_tx.send(AgentToServer::DockerOperation {
                                                request_id,
                                                success: false,
                                                message: err,
                                                resource_id: None,
                                                snapshots: Vec::new(),
                                                snapshot: None,
                                            });
                                        }
                                    }
                                });
                            }
                            Ok(ServerToAgent::UpdateAgent { version }) => {
                                tracing::info!(
                                    target_version = %version,
                                    own_version = managez_core::BUILD_VERSION,
                                    "server requested an agent update"
                                );
                                if version == managez_core::BUILD_VERSION {
                                    tracing::info!("agent is already on the requested version; ignoring update");
                                } else {
                                    start_agent_update(
                                        config,
                                        origin,
                                        &event_tx,
                                        &update_in_progress,
                                        version,
                                    );
                                }
                            }
                            Ok(ServerToAgent::Error { message }) => {
                                bail!("server reported error: {message}");
                            }
                            Err(err) => {
                                tracing::warn!(error = %err, "invalid message from server");
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        sink.send(Message::Pong(payload))
                            .await
                            .context("failed to send pong")?;
                    }
                    Some(Ok(Message::Close(_))) | None => return Ok(()),
                    Some(Err(err)) => return Err(anyhow::anyhow!("websocket error: {err}")),
                    _ => {}
                }
            }
        }
    }
}
