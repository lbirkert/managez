use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Backend kinds the platform knows how to talk to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Proxmox,
    Docker,
    Standalone,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::Proxmox => "proxmox",
            ProviderKind::Docker => "docker",
            ProviderKind::Standalone => "standalone",
        }
    }
}

impl std::str::FromStr for ProviderKind {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "proxmox" => Ok(ProviderKind::Proxmox),
            "docker" => Ok(ProviderKind::Docker),
            "standalone" => Ok(ProviderKind::Standalone),
            other => Err(format!("unknown provider kind: {other}")),
        }
    }
}

/// What a provider supports. The UI uses this to enable or hide controls.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderCapabilities {
    pub metrics: bool,
    pub start_stop_restart: bool,
    pub console: bool,
    pub vnc: bool,
}

impl ProviderCapabilities {
    pub fn none() -> Self {
        Self {
            metrics: false,
            start_stop_restart: false,
            console: false,
            vnc: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Resource {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub state: ResourceState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceState {
    Running,
    Stopped,
    Paused,
    Unknown,
}

impl ResourceState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Stopped => "stopped",
            Self::Paused => "paused",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceMetrics {
    pub cpu_percent: Option<f32>,
    pub memory_used_bytes: Option<u64>,
    pub memory_total_bytes: Option<u64>,
    pub disk_used_bytes: Option<u64>,
    pub disk_total_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceAction {
    Start,
    Stop,
    Restart,
}

impl ResourceAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "start" => Some(Self::Start),
            "stop" => Some(Self::Stop),
            "restart" => Some(Self::Restart),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsoleKind {
    Serial,
    Shell,
    Vnc,
}

/// Connection info returned to the browser to establish a console session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsoleSession {
    pub websocket_url: String,
    pub token: String,
    pub expires_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("not implemented")]
    NotImplemented,
    #[error("resource not found: {0}")]
    NotFound(String),
    #[error("operation not supported by this provider")]
    Unsupported,
    #[error("provider error: {0}")]
    Upstream(String),
}

/// The single extension point for all infrastructure backends.
///
/// Implementations are stateless per connection: credentials and endpoints
/// live inside the struct, while the platform passes only resource ids.
#[async_trait]
pub trait Provider: Send + Sync {
    fn kind(&self) -> ProviderKind;
    fn capabilities(&self) -> ProviderCapabilities;
    async fn test_connection(&self) -> Result<(), ProviderError>;
    async fn list_resources(&self) -> Result<Vec<Resource>, ProviderError>;
    async fn get_metrics(&self, resource_id: &str) -> Result<ResourceMetrics, ProviderError>;
    async fn perform_action(
        &self,
        resource_id: &str,
        action: ResourceAction,
    ) -> Result<(), ProviderError>;
    async fn open_console(
        &self,
        resource_id: &str,
        kind: ConsoleKind,
    ) -> Result<ConsoleSession, ProviderError>;
}
