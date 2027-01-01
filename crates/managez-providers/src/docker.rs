use async_trait::async_trait;
use managez_core::{
    ConsoleKind, ConsoleSession, Provider, ProviderCapabilities, ProviderError, ProviderKind,
    Resource, ResourceAction, ResourceMetrics,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DockerConfig {
    /// Docker Engine API endpoint, e.g. unix:///var/run/docker.sock or tcp://host:2375.
    pub endpoint: String,
}

/// Docker provider (standalone engines and later Swarm).
///
/// NOTE: scaffold only. Docker Engine API integration lands in the next milestone.
pub struct DockerProvider {
    #[allow(dead_code)]
    config: DockerConfig,
}

impl DockerProvider {
    pub fn from_config(config: &Value) -> Result<Self, ProviderError> {
        let parsed: DockerConfig = serde_json::from_value(config.clone())
            .map_err(|e| ProviderError::Upstream(format!("invalid docker config: {e}")))?;
        Ok(Self { config: parsed })
    }
}

#[async_trait]
impl Provider for DockerProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Docker
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            metrics: true,
            start_stop_restart: true,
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
        Err(ProviderError::NotImplemented)
    }

    async fn open_console(
        &self,
        _resource_id: &str,
        _kind: ConsoleKind,
    ) -> Result<ConsoleSession, ProviderError> {
        Err(ProviderError::NotImplemented)
    }
}
