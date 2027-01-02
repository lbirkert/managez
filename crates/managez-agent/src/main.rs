mod config;
mod connection;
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
use crate::connection::run_connection;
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
