use async_trait::async_trait;
use managez_core::{
    ConsoleKind, ConsoleSession, Provider, ProviderCapabilities, ProviderError, ProviderKind,
    Resource, ResourceAction, ResourceMetrics,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct StandaloneConfig {
    pub hostname: String,
    #[serde(default = "default_ssh_port")]
    pub ssh_port: u16,
    #[serde(default = "default_ssh_user")]
    pub ssh_user: String,
}

fn default_ssh_port() -> u16 {
    22
}

fn default_ssh_user() -> String {
    "root".to_owned()
}

/// Standalone machine provider (metrics over SSH / node_exporter, shell console).
///
/// NOTE: scaffold only. SSH/agent integration lands in the next milestone.
pub struct StandaloneProvider {
    #[allow(dead_code)]
    config: StandaloneConfig,
}

impl StandaloneProvider {
    pub fn from_config(config: &Value) -> Result<Self, ProviderError> {
        let parsed: StandaloneConfig = serde_json::from_value(config.clone())
            .map_err(|e| ProviderError::Upstream(format!("invalid standalone config: {e}")))?;
        Ok(Self { config: parsed })
    }
}

#[async_trait]
impl Provider for StandaloneProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Standalone
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            metrics: true,
            start_stop_restart: false,
            console: true,
            vnc: false,
        }
    }

    async fn test_connection(&self) -> Result<(), ProviderError> {
        Err(ProviderError::NotImplemented)
    }

    async fn list_resources(&self) -> Result<Vec<Resource>, ProviderError> {
        Err(ProviderError::NotImplemented)
    }

    async fn get_metrics(&self, _resource_id: &str) -> Result<ResourceMetrics, ProviderError> {
        Err(ProviderError::NotImplemented)
    }

    async fn perform_action(
        &self,
        _resource_id: &str,
        _action: ResourceAction,
    ) -> Result<(), ProviderError> {
        Err(ProviderError::Unsupported)
    }

    async fn open_console(
        &self,
        _resource_id: &str,
        _kind: ConsoleKind,
    ) -> Result<ConsoleSession, ProviderError> {
        Err(ProviderError::NotImplemented)
    }
}
