//! Provider implementations and the factory that builds them from stored
//! connection records. Each backend lives in its own module behind the
//! `managez_core::Provider` trait.

mod docker;
mod proxmox;
mod standalone;

use std::sync::Arc;

use managez_core::{Provider, ProviderError, ProviderKind};
use serde_json::Value;

pub use docker::DockerProvider;
pub use proxmox::ProxmoxProvider;
pub use standalone::StandaloneProvider;

/// Build a provider instance from its persisted kind + JSON config.
///
/// Credentials are intentionally not accepted here yet: secret storage /
/// envelope encryption is a planned step before real backend calls go live.
pub fn build_provider(
    kind: ProviderKind,
    config: &Value,
) -> Result<Arc<dyn Provider>, ProviderError> {
    let provider: Arc<dyn Provider> = match kind {
        ProviderKind::Proxmox => Arc::new(ProxmoxProvider::from_config(config)?),
        ProviderKind::Docker => Arc::new(DockerProvider::from_config(config)?),
        ProviderKind::Standalone => Arc::new(StandaloneProvider::from_config(config)?),
    };
    Ok(provider)
}
