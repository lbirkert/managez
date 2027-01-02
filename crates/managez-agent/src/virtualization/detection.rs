//! Detection and dispatch for installed virtualization providers.

use std::path::Path;

use managez_core::{ResourceAction, VirtualResource, VirtualizationSnapshot};
use tokio::process::Command;

use super::{DetectedProvider, DockerClient, collect_proxmox, perform_proxmox_action};

pub(super) fn provider_name(provider: &DetectedProvider) -> &'static str {
    match provider {
        DetectedProvider::Docker(_) => "docker",
        DetectedProvider::Proxmox => "proxmox",
    }
}

pub(super) async fn detect_providers() -> Vec<DetectedProvider> {
    let mut providers = Vec::new();
    if let Some(client) = DockerClient::connect().await {
        providers.push(DetectedProvider::Docker(client));
    }
    if proxmox_available().await {
        providers.push(DetectedProvider::Proxmox);
    }
    providers
}

pub(super) fn provider_for_resource_kind(kind: &str) -> &'static str {
    match kind {
        "container" => "docker",
        "lxc" | "vm" => "proxmox",
        _ => "",
    }
}

pub(super) async fn collect_all_snapshots(
    providers: &[DetectedProvider],
) -> Vec<VirtualizationSnapshot> {
    let mut snapshots = Vec::new();
    for provider in providers {
        if let Ok(snapshot) = collect_snapshot(provider).await {
            snapshots.push(snapshot);
        }
    }
    snapshots
}

async fn proxmox_available() -> bool {
    if !Path::new("/etc/pve").is_dir() {
        return false;
    }
    #[cfg(unix)]
    {
        let status = Command::new("sh")
            .args(["-c", "command -v pvesh >/dev/null 2>&1"])
            .status()
            .await;
        matches!(status, Ok(status) if status.success())
    }
    #[cfg(not(unix))]
    {
        false
    }
}

pub(super) async fn collect_snapshot(
    provider: &DetectedProvider,
) -> Result<VirtualizationSnapshot, String> {
    match provider {
        DetectedProvider::Docker(client) => client.collect().await,
        DetectedProvider::Proxmox => collect_proxmox().await,
    }
}

pub(super) async fn perform_provider_action(
    provider: &DetectedProvider,
    resource: &VirtualResource,
    action: ResourceAction,
) -> Result<(), String> {
    match provider {
        DetectedProvider::Docker(client) => client.perform_action(&resource.id, action).await,
        DetectedProvider::Proxmox => perform_proxmox_action(resource, action).await,
    }
}
