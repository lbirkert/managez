use async_trait::async_trait;
use managez_core::{
    ConsoleKind, ConsoleSession, Provider, ProviderCapabilities, ProviderError, ProviderKind,
    Resource, ResourceAction, ResourceMetrics,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProxmoxConfig {
    /// e.g. https://pve.example.com:8006
    pub base_url: String,
    #[serde(default)]
    pub insecure_tls: bool,
}

/// Proxmox VE provider (VMs and LXC containers).
///
/// NOTE: scaffold only. API calls (token auth, /cluster/resources,
/// start/stop/reboot, VNC websocket tickets) land in the next milestone.
pub struct ProxmoxProvider {
    #[allow(dead_code)]
    config: ProxmoxConfig,
}

impl ProxmoxProvider {
    pub fn from_config(config: &Value) -> Result<Self, ProviderError> {
        let parsed: ProxmoxConfig = serde_json::from_value(config.clone())
            .map_err(|e| ProviderError::Upstream(format!("invalid proxy config: {e}")))?;
        Ok(Self { config: parsed })
    }
}

#[async_trait]
impl Provider for ProxmoxProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Proxmox
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            metrics: true,
            start_stop_restart: true,
            console: true,
            vnc: true,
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
