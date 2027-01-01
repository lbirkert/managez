mod config;
mod hostinfo;
mod metrics;
mod power;
mod rfb_proxy;
mod terminal;
mod update;
mod virtualization;
mod vnc;
mod vnc_provision;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use futures_util::{SinkExt, StreamExt};
use managez_core::{
    AGENT_PROTOCOL_VERSION, AgentToServer, EnrollmentRequest, EnrollmentResponse, ServerToAgent,
};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

use crate::config::AgentConfig;
use crate::metrics::MetricsCollector;
use crate::terminal::TerminalManager;
use crate::virtualization::VirtualizationManager;
use crate::vnc::VncManager;

#[derive(Debug, Parser)]
#[command(name = "managez-agent", version = managez_core::BUILD_VERSION, about = "managez host agent")]
struct Cli {
    /// Path to the agent config file.
    #[arg(
        long,
        global = true,
        env = "MANAGEZ_AGENT_CONFIG",
        default_value = "/etc/managez/agent.json"
    )]
    config: PathBuf,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Enroll this machine using its machine API key.
    Enroll {
        /// Base URL of the managez server, e.g. https://managez.example.com
        #[arg(long)]
        server: String,
        /// Machine API key from the machine's Install Agent popup.
        #[arg(long = "api-key", alias = "token")]
        api_key: String,
        /// Optional friendly display name for this machine.
        #[arg(long)]
        name: Option<String>,
        /// Local VNC server address used for browser VNC sessions.
        #[arg(long, default_value = "127.0.0.1:5900")]
        vnc_target: String,
    },
    /// Connect to the server and send metrics heartbeats.
    Run,
    /// Enroll without writing config and run transiently.
    Transient {
        /// Base URL of the managez server, e.g. https://managez.example.com
        #[arg(long)]
        server: String,
        /// Machine API key from the machine's Install Agent popup.
        #[arg(long = "api-key", alias = "token")]
        api_key: String,
        /// Optional friendly display name for this machine.
        #[arg(long)]
        name: Option<String>,
        /// Local VNC server address used for browser VNC sessions.
        #[arg(long, default_value = "127.0.0.1:5900")]
        vnc_target: String,
    },
    /// Show the local agent configuration summary.
    Status,
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing();
    if let Ok(path) = std::env::var(update::ENV_REMOVE_EXE) {
        let _ = std::fs::remove_file(path);
    }
    if let Ok(path) = std::env::var(update::ENV_CLEANUP_DIR) {
        let _ = std::fs::remove_dir_all(path);
    }
    let cli = Cli::parse();

    match cli.command {
        Command::Enroll {
            server,
            api_key,
            name,
            vnc_target,
        } => enroll(&server, &api_key, name.as_deref(), &vnc_target, &cli.config).await,
        Command::Run => run_agent(&cli.config).await,
        Command::Transient {
            server,
            api_key,
            name,
            vnc_target,
        } => run_transient(&server, &api_key, name.as_deref(), &vnc_target).await,
        Command::Status => {
            let config = AgentConfig::load(&cli.config)?;
            println!("config: {}", cli.config.display());
            println!("server: {}", config.server_url);
            println!("agent_id: {}", config.agent_id);
            println!(
                "heartbeat_interval_seconds: {}",
                config.heartbeat_interval_seconds
            );
            println!("vnc_target: {}", config.vnc_target);
            println!("vnc_auto: {}", config.vnc_auto);
            println!(
                "vnc_password: {}",
                if config.vnc_password.is_some() {
                    "configured"
                } else {
                    "none"
                }
            );
            Ok(())
        }
    }
}

fn init_tracing() {
    tracing_subscriber::registry()
        .with(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,managez_agent=debug")),
        )
        .with(fmt::layer())
        .init();
}

fn normalize_server_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        bail!("server URL must start with http:// or https://");
    }
    Ok(trimmed.to_owned())
}

async fn enroll_remote(
    server: &str,
    api_key: &str,
    name: Option<&str>,
    vnc_target: &str,
    transient: bool,
) -> Result<(AgentConfig, String)> {
    let server_url = normalize_server_url(server)?;
    let api_key = api_key.trim();
    if api_key.is_empty() {
        bail!("machine API key must not be empty");
    }

    let hostname = sysinfo::System::host_name()
        .ok()
        .filter(|h| !h.trim().is_empty())
        .unwrap_or_else(|| "unknown".to_owned());
    let payload = EnrollmentRequest {
        api_key: api_key.to_owned(),
        name: name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned),
        hostname: hostname.clone(),
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        agent_version: Some(managez_core::BUILD_VERSION.to_owned()),
        transient,
    };

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .context("failed to build HTTP client")?;
    let url = format!("{server_url}/api/agent/enroll");
    let response = client
        .post(&url)
        .json(&payload)
        .send()
        .await
        .with_context(|| format!("failed to reach {url}"))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("enrollment failed ({status}): {}", body.trim());
    }
    let enrolled: EnrollmentResponse =
        serde_json::from_str(&body).context("invalid enrollment response from server")?;

    let config = AgentConfig {
        server_url,
        agent_id: enrolled.agent_id,
        agent_token: enrolled.agent_token,
        heartbeat_interval_seconds: enrolled.heartbeat_interval_seconds,
        vnc_target: vnc_target.trim().to_owned(),
        vnc_auto: true,
        vnc_password: None,
    };
    Ok((config, hostname))
}

async fn enroll(
    server: &str,
    api_key: &str,
    name: Option<&str>,
    vnc_target: &str,
    config_path: &Path,
) -> Result<()> {
    let (config, hostname) = enroll_remote(server, api_key, name, vnc_target, false).await?;
    config.save(config_path)?;

    println!("Enrolled {} as agent {}", hostname, config.agent_id);
    println!("Config written to {}", config_path.display());
    Ok(())
}

async fn run_transient(
    server: &str,
    api_key: &str,
    name: Option<&str>,
    vnc_target: &str,
) -> Result<()> {
    let (config, hostname) = enroll_remote(server, api_key, name, vnc_target, true).await?;
    println!(
        "Enrolled {} transiently as agent {} (no configuration written)",
        hostname, config.agent_id
    );
    run_agent_config(&config, update::RunOrigin::Transient).await
}

/// Downloads/builds the requested agent in the background while the current
/// process keeps its WebSocket and heartbeats alive. On success `reexec`
/// replaces this process; on failure the existing agent simply keeps running.
fn start_agent_update(
    config: &AgentConfig,
    origin: &update::RunOrigin,
    event_tx: &tokio::sync::mpsc::UnboundedSender<AgentToServer>,
    update_in_progress: &Arc<AtomicBool>,
    version: String,
) {
    if version.is_empty() || version == managez_core::BUILD_VERSION {
        return;
    }
    if update_in_progress.swap(true, Ordering::SeqCst) {
        tracing::info!(target_version = %version, "agent update is already in progress");
        return;
    }
    let _ = event_tx.send(AgentToServer::UpdateStatus {
        target_version: version.clone(),
        state: "updating".to_owned(),
        message: Some("Downloading and preparing the new agent build".to_owned()),
    });
    let config = config.clone();
    let origin = origin.clone();
    let event_tx = event_tx.clone();
    let update_in_progress = update_in_progress.clone();
    tokio::spawn(async move {
        tracing::info!(target_version = %version, "starting background agent update");
        if let Err(err) = update::update_and_reexec(&config, &origin, &version).await {
            tracing::warn!(
                error = %err,
                "automatic agent update failed; continuing with current version"
            );
            let _ = event_tx.send(AgentToServer::UpdateStatus {
                target_version: version,
                state: "failed".to_owned(),
                message: Some(err.to_string()),
            });
        }
        update_in_progress.store(false, Ordering::SeqCst);
    });
}

fn send_file_result(
    event_tx: &tokio::sync::mpsc::UnboundedSender<AgentToServer>,
    request_id: managez_core::Snowflake,
    result: Result<(), String>,
) {
    let (success, message) = match result {
        Ok(()) => (true, String::new()),
        Err(err) => (false, err),
    };
    let _ = event_tx.send(AgentToServer::FileResponse {
        request_id,
        success,
        message,
        entries: Vec::new(),
        content: None,
    });
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Debug)]
struct RestartForUpdate(String);

impl std::fmt::Display for RestartForUpdate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for RestartForUpdate {}

async fn run_agent(config_path: &Path) -> Result<()> {
    let config = match std::env::var(update::ENV_CONFIG_JSON) {
        Ok(raw) if !raw.trim().is_empty() => {
            serde_json::from_str(&raw).context("invalid inline agent config")?
        }
        _ => AgentConfig::load(config_path)?,
    };
    run_agent_config(
        &config,
        update::RunOrigin::ConfigFile(config_path.to_path_buf()),
    )
    .await
}

async fn run_agent_config(config: &AgentConfig, origin: update::RunOrigin) -> Result<()> {
    tracing::info!(
        server = %config.server_url,
        agent_id = %config.agent_id,
        version = managez_core::BUILD_VERSION,
        "starting managez-agent"
    );

    let result = tokio::select! {
        result = run_loop(config, &origin) => result,
        _ = tokio::signal::ctrl_c() => {
            tracing::info!("shutting down");
            Ok(())
        }
    };
    if let Err(err) = &result
        && err.downcast_ref::<RestartForUpdate>().is_some()
    {
        tracing::info!(error = %err, "exiting so the launcher can fetch a fresh agent");
        std::process::exit(75);
    }
    result
}

async fn run_loop(config: &AgentConfig, origin: &update::RunOrigin) -> Result<()> {
    let mut backoff = Duration::from_secs(1);
    loop {
        let connected = match run_connection(config, origin).await {
            Ok(()) => {
                tracing::warn!("connection closed; reconnecting");
                true
            }
            Err(err) => {
                if err.downcast_ref::<RestartForUpdate>().is_some() {
                    return Err(err);
                }
                tracing::warn!(error = %err, "connection failed");
                false
            }
        };

        tokio::time::sleep(backoff).await;
        if connected {
            backoff = Duration::from_secs(1);
        } else {
            backoff = (backoff * 2).min(Duration::from_secs(60));
        }
    }
}

async fn run_connection(config: &AgentConfig, origin: &update::RunOrigin) -> Result<()> {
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
