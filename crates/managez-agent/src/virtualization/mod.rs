//! Local virtualization host detection and resource management.
//!
//! The agent looks for a Proxmox VE installation or a Docker daemon on the
//! machine it runs on and reports discovered containers/VMs back to the
//! server. This keeps virtualization hosts behind the same outbound,
//! agent-first connection as standalone machines.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
mod detection;
mod docker;
mod proxmox;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use docker::DockerClient;
use docker::*;

use detection::{
    collect_all_snapshots, collect_snapshot, detect_providers, perform_provider_action,
    provider_for_resource_kind, provider_name,
};
use proxmox::{
    collect_proxmox, lxc_file_create, lxc_file_delete, lxc_file_list, lxc_file_read,
    lxc_file_transfer, lxc_file_write, perform_proxmox_action, run_proxmox_command,
};

use crate::terminal::TerminalCommand;
use base64::Engine as _;
use futures_util::StreamExt;
use managez_core::{
    DockerContainerConfig, DockerImage, FileEntry, ResourceAction, ResourcePort, ResourceState,
    VirtualResource, VirtualizationInfoField, VirtualizationSnapshot,
};
use serde_json::{Map, Value, json};
use tokio::process::Command;
use tokio::sync::{Mutex, RwLock};

#[derive(Clone)]
pub struct VirtualizationManager {
    providers: Arc<Mutex<Option<Vec<DetectedProvider>>>>,
    resources: Arc<RwLock<HashMap<String, VirtualResource>>>,
    resource_providers: Arc<RwLock<HashMap<String, String>>>,
    detect_lock: Arc<Mutex<()>>,
}

/// Local VNC endpoint created from a Proxmox `vncproxy` call.
pub struct VncProxyEndpoint {
    pub address: String,
    pub password: Option<String>,
}

#[derive(Clone)]
enum DetectedProvider {
    Docker(DockerClient),
    Proxmox,
}

#[derive(Clone)]
enum FileTarget {
    Docker { client: DockerClient, id: String },
    Lxc { vmid: u32 },
}

impl FileTarget {
    async fn list(&self, path: &str) -> Result<Vec<FileEntry>, String> {
        match self {
            Self::Docker { client, id } => client.file_list(id, path).await,
            Self::Lxc { vmid } => lxc_file_list(*vmid, path).await,
        }
    }

    async fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        match self {
            Self::Docker { client, id } => client.file_read(id, path).await,
            Self::Lxc { vmid } => lxc_file_read(*vmid, path).await,
        }
    }

    async fn write(&self, path: &str, data: &[u8]) -> Result<(), String> {
        match self {
            Self::Docker { client, id } => client.file_write(id, path, data).await,
            Self::Lxc { vmid } => lxc_file_write(*vmid, path, data).await,
        }
    }

    async fn create(&self, path: &str, directory: bool) -> Result<(), String> {
        match self {
            Self::Docker { client, id } => {
                if directory {
                    client.file_mkdir(id, path).await
                } else {
                    client.file_create_file(id, path).await
                }
            }
            Self::Lxc { vmid } => lxc_file_create(*vmid, path, directory).await,
        }
    }

    async fn delete(&self, path: &str) -> Result<(), String> {
        match self {
            Self::Docker { client, id } => client.file_delete(id, path).await,
            Self::Lxc { vmid } => lxc_file_delete(*vmid, path).await,
        }
    }

    async fn transfer(&self, from: &str, to: &str, copy: bool) -> Result<(), String> {
        match self {
            Self::Docker { client, id } => client.file_transfer(id, from, to, copy).await,
            Self::Lxc { vmid } => lxc_file_transfer(*vmid, from, to, copy).await,
        }
    }
}

impl VirtualizationManager {
    pub fn new() -> Self {
        Self {
            providers: Arc::new(Mutex::new(None)),
            resources: Arc::new(RwLock::new(HashMap::new())),
            resource_providers: Arc::new(RwLock::new(HashMap::new())),
            detect_lock: Arc::new(Mutex::new(())),
        }
    }

    async fn ensure_providers(&self) -> Vec<DetectedProvider> {
        if let Some(providers) = self.providers.lock().await.clone() {
            return providers;
        }
        let _detect_guard = self.detect_lock.lock().await;
        if let Some(providers) = self.providers.lock().await.clone() {
            return providers;
        }
        let detected = detect_providers().await;
        for provider in &detected {
            tracing::info!(provider = %provider_name(provider), "detected virtualization host");
        }
        *self.providers.lock().await = Some(detected.clone());
        detected
    }

    async fn docker_client(&self) -> Result<DockerClient, String> {
        self.ensure_providers()
            .await
            .into_iter()
            .find_map(|provider| match provider {
                DetectedProvider::Docker(client) => Some(client),
                DetectedProvider::Proxmox => None,
            })
            .ok_or_else(|| "no Docker host detected on this machine".to_owned())
    }

    async fn store_snapshot(&self, snapshot: &VirtualizationSnapshot) {
        let provider = snapshot.provider.clone();
        let mut providers_map = self.resource_providers.write().await;
        let stale_ids: Vec<String> = providers_map
            .iter()
            .filter(|(_, kind)| kind.as_str() == provider)
            .map(|(id, _)| id.clone())
            .collect();
        providers_map.retain(|_, kind| kind.as_str() != provider);
        for resource in &snapshot.resources {
            providers_map.insert(resource.id.clone(), provider.clone());
        }
        drop(providers_map);
        let mut resources = self.resources.write().await;
        for id in stale_ids {
            resources.remove(&id);
        }
        for resource in &snapshot.resources {
            resources.insert(resource.id.clone(), resource.clone());
        }
    }

    async fn cached_resource_with_provider(
        &self,
        resource_id: &str,
    ) -> Result<(DetectedProvider, VirtualResource), String> {
        if let Some(resource) = self.resources.read().await.get(resource_id).cloned() {
            let provider_kind = self
                .resource_providers
                .read()
                .await
                .get(resource_id)
                .cloned()
                .unwrap_or_else(|| provider_for_resource_kind(&resource.kind).to_owned());
            if let Some(provider) = self
                .ensure_providers()
                .await
                .into_iter()
                .find(|provider| provider_name(provider) == provider_kind)
            {
                return Ok((provider, resource));
            }
        }
        let snapshots = collect_all_snapshots(&self.ensure_providers().await).await;
        for snapshot in &snapshots {
            self.store_snapshot(snapshot).await;
        }
        if let Some(resource) = self.resources.read().await.get(resource_id).cloned() {
            let provider_kind = self
                .resource_providers
                .read()
                .await
                .get(resource_id)
                .cloned()
                .unwrap_or_else(|| provider_for_resource_kind(&resource.kind).to_owned());
            if let Some(provider) = self
                .ensure_providers()
                .await
                .into_iter()
                .find(|provider| provider_name(provider) == provider_kind)
            {
                return Ok((provider, resource));
            }
        }
        Err(format!("resource not found: {resource_id}"))
    }

    pub async fn collect_all(&self) -> Vec<VirtualizationSnapshot> {
        let providers = self.ensure_providers().await;
        let mut snapshots = Vec::new();
        for provider in &providers {
            let snapshot = match collect_snapshot(provider).await {
                Ok(snapshot) => snapshot,
                Err(err) => {
                    tracing::warn!(error = %err, provider = %provider_name(provider), "failed to collect virtualization resources");
                    VirtualizationSnapshot {
                        provider: provider_name(provider).to_owned(),
                        provider_version: None,
                        info: Vec::new(),
                        resources: Vec::new(),
                    }
                }
            };
            self.store_snapshot(&snapshot).await;
            tracing::debug!(
                provider = %snapshot.provider,
                resources = snapshot.resources.len(),
                "collected virtualization resources"
            );
            snapshots.push(snapshot);
        }
        snapshots
    }

    pub async fn shell_command(&self, resource_id: &str) -> Result<TerminalCommand, String> {
        let (provider, resource) = self.cached_resource_with_provider(resource_id).await?;
        match provider {
            DetectedProvider::Docker(client) => {
                if resource.kind != "container" {
                    return Err("console is only available for Docker containers".to_owned());
                }
                let mut env = Vec::new();
                if !client.endpoint.is_empty() {
                    env.push(("DOCKER_HOST".to_owned(), client.endpoint.clone()));
                }
                Ok(TerminalCommand {
                    program: "docker".to_owned(),
                    args: vec![
                        "exec".to_owned(),
                        "-it".to_owned(),
                        resource.id.clone(),
                        "sh".to_owned(),
                        "-c".to_owned(),
                        "if command -v bash >/dev/null 2>&1; then exec bash; else exec sh; fi"
                            .to_owned(),
                    ],
                    env,
                })
            }
            DetectedProvider::Proxmox => {
                if resource.kind != "lxc" {
                    return Err(
                        "console is only available for Proxmox LXC containers; use VNC for VMs"
                            .to_owned(),
                    );
                }
                let (_, vmid) = parse_proxmox_resource(&resource)?;
                Ok(TerminalCommand {
                    program: "pct".to_owned(),
                    args: vec!["enter".to_owned(), vmid.to_string()],
                    env: Vec::new(),
                })
            }
        }
    }

    /// Opens a Proxmox VNC proxy for a VM or LXC container and returns its
    /// local address (with the password the proxy expects).
    pub async fn vnc_endpoint(&self, resource_id: &str) -> Result<VncProxyEndpoint, String> {
        let (provider, resource) = self.cached_resource_with_provider(resource_id).await?;
        match provider {
            DetectedProvider::Proxmox => {
                if resource.kind != "vm" && resource.kind != "lxc" {
                    return Err("VNC is only available for Proxmox VMs and containers".to_owned());
                }
                let (resource_type, vmid) = parse_proxmox_resource(&resource)?;
                if resource_type != "qemu" && resource_type != "lxc" {
                    return Err(
                        "VNC is only available for Proxmox QEMU VMs and LXC containers".to_owned(),
                    );
                }
                let node = resource
                    .node
                    .as_deref()
                    .ok_or_else(|| "Proxmox resource is missing its node".to_owned())?;
                let path = format!("/nodes/{node}/{resource_type}/{vmid}/vncproxy");
                let value = run_proxmox_command(&[
                    "create",
                    &path,
                    "--websocket",
                    "1",
                    "--output-format",
                    "json",
                ])
                .await?;
                let port = value["port"]
                    .as_u64()
                    .map(|port| port as u16)
                    .or_else(|| {
                        value["port"]
                            .as_str()
                            .and_then(|port| port.parse::<u16>().ok())
                    })
                    .ok_or_else(|| "Proxmox vncproxy response did not include a port".to_owned())?;
                let password = value["password"]
                    .as_str()
                    .filter(|password| !password.is_empty())
                    .map(str::to_owned);
                Ok(VncProxyEndpoint {
                    address: format!("127.0.0.1:{port}"),
                    password,
                })
            }
            DetectedProvider::Docker(_) => {
                Err("VNC is only available for Proxmox VMs and containers".to_owned())
            }
        }
    }

    pub async fn list_docker_images(&self) -> Result<Vec<DockerImage>, String> {
        self.docker_client().await?.list_images().await
    }

    pub async fn create_docker_container(
        &self,
        config: &DockerContainerConfig,
    ) -> Result<(String, Option<VirtualizationSnapshot>), String> {
        let client = self.docker_client().await?;
        let provider = DetectedProvider::Docker(client.clone());
        let container_id = client.create_container(config, None).await?;
        tokio::time::sleep(Duration::from_millis(350)).await;
        match collect_snapshot(&provider).await {
            Ok(snapshot) => {
                self.store_snapshot(&snapshot).await;
                Ok((container_id, Some(snapshot)))
            }
            Err(err) => {
                tracing::warn!(error = %err, "failed to refresh virtualization after container create");
                Ok((container_id, None))
            }
        }
    }

    pub async fn inspect_docker_container(
        &self,
        resource_id: &str,
    ) -> Result<DockerContainerConfig, String> {
        let client = self.docker_client().await?;
        let (_, resource) = self.cached_resource_with_provider(resource_id).await?;
        if resource.kind != "container" {
            return Err("only Docker containers can be configured".to_owned());
        }
        client.inspect_container_config(resource_id).await
    }

    pub async fn update_docker_container(
        &self,
        resource_id: &str,
        config: &DockerContainerConfig,
    ) -> Result<(String, Option<VirtualizationSnapshot>), String> {
        let client = self.docker_client().await?;
        let provider = DetectedProvider::Docker(client.clone());
        let (_, resource) = self.cached_resource_with_provider(resource_id).await?;
        if resource.kind != "container" {
            return Err("only Docker containers can be configured".to_owned());
        }
        let container_id = client.create_container(config, Some(resource_id)).await?;
        tokio::time::sleep(Duration::from_millis(350)).await;
        match collect_snapshot(&provider).await {
            Ok(snapshot) => {
                self.store_snapshot(&snapshot).await;
                Ok((container_id, Some(snapshot)))
            }
            Err(err) => {
                tracing::warn!(error = %err, "failed to refresh virtualization after container update");
                Ok((container_id, None))
            }
        }
    }

    pub async fn file_list(
        &self,
        resource_id: Option<&str>,
        path: &str,
    ) -> Result<Vec<FileEntry>, String> {
        match self.file_target(resource_id).await? {
            Some(target) => target.list(path).await,
            None => host_file_list(path),
        }
    }

    pub async fn file_read(&self, resource_id: Option<&str>, path: &str) -> Result<String, String> {
        match self.file_target(resource_id).await? {
            Some(target) => {
                let bytes = target.read(path).await?;
                Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
            }
            None => {
                let bytes = tokio::task::spawn_blocking({
                    let path = path.to_owned();
                    move || -> Result<Vec<u8>, String> {
                        let metadata = std::fs::metadata(&path).map_err(|err| err.to_string())?;
                        if metadata.len() > 4 * 1024 * 1024 {
                            return Err(
                                "file is too large to open in the editor (max 4 MB)".to_owned()
                            );
                        }
                        std::fs::read(&path).map_err(|err| err.to_string())
                    }
                })
                .await
                .map_err(|err| err.to_string())??;
                Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
            }
        }
    }

    pub async fn file_write(
        &self,
        resource_id: Option<&str>,
        path: &str,
        content: &str,
    ) -> Result<(), String> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(content)
            .map_err(|err| format!("invalid file content encoding: {err}"))?;
        match self.file_target(resource_id).await? {
            Some(target) => target.write(path, &bytes).await,
            None => {
                let path = path.to_owned();
                tokio::task::spawn_blocking(move || {
                    std::fs::write(path, bytes).map_err(|err| err.to_string())
                })
                .await
                .map_err(|err| err.to_string())?
            }
        }
    }

    pub async fn file_create(
        &self,
        resource_id: Option<&str>,
        path: &str,
        directory: bool,
    ) -> Result<(), String> {
        match self.file_target(resource_id).await? {
            Some(target) => target.create(path, directory).await,
            None => {
                let path = path.to_owned();
                tokio::task::spawn_blocking(move || -> Result<(), String> {
                    if path == "/" || path.is_empty() {
                        return Err("invalid path".to_owned());
                    }
                    if directory {
                        std::fs::create_dir(&path).map_err(|err| err.to_string())
                    } else {
                        std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&path)
                            .map(|_| ())
                            .map_err(|err| err.to_string())
                    }
                })
                .await
                .map_err(|err| err.to_string())?
            }
        }
    }

    pub async fn file_delete(&self, resource_id: Option<&str>, path: &str) -> Result<(), String> {
        if path.trim().is_empty() || path.trim() == "/" {
            return Err("refusing to delete the root directory".to_owned());
        }
        match self.file_target(resource_id).await? {
            Some(target) => target.delete(path).await,
            None => {
                let path = path.to_owned();
                tokio::task::spawn_blocking(move || -> Result<(), String> {
                    let metadata =
                        std::fs::symlink_metadata(&path).map_err(|err| err.to_string())?;
                    if metadata.is_dir() {
                        std::fs::remove_dir_all(&path).map_err(|err| err.to_string())
                    } else {
                        std::fs::remove_file(&path).map_err(|err| err.to_string())
                    }
                })
                .await
                .map_err(|err| err.to_string())?
            }
        }
    }

    pub async fn file_transfer(
        &self,
        resource_id: Option<&str>,
        from_path: &str,
        to_path: &str,
        copy: bool,
    ) -> Result<(), String> {
        if from_path.trim() == "/" || to_path.trim().is_empty() || to_path.trim() == "/" {
            return Err("invalid path".to_owned());
        }
        match self.file_target(resource_id).await? {
            Some(target) => target.transfer(from_path, to_path, copy).await,
            None => {
                if copy && Path::new(to_path).starts_with(Path::new(from_path)) {
                    return Err("cannot copy a path into itself".to_owned());
                }
                let from_path = from_path.to_owned();
                let to_path = to_path.to_owned();
                tokio::task::spawn_blocking(move || -> Result<(), String> {
                    if copy {
                        copy_path(Path::new(&from_path), Path::new(&to_path))
                    } else if std::fs::rename(&from_path, &to_path).is_ok() {
                        Ok(())
                    } else {
                        copy_path(Path::new(&from_path), Path::new(&to_path))?;
                        let metadata =
                            std::fs::symlink_metadata(&from_path).map_err(|err| err.to_string())?;
                        if metadata.is_dir() {
                            std::fs::remove_dir_all(&from_path).map_err(|err| err.to_string())
                        } else {
                            std::fs::remove_file(&from_path).map_err(|err| err.to_string())
                        }
                    }
                })
                .await
                .map_err(|err| err.to_string())?
            }
        }
    }

    async fn file_target(&self, resource_id: Option<&str>) -> Result<Option<FileTarget>, String> {
        let Some(resource_id) = resource_id.map(str::trim).filter(|id| !id.is_empty()) else {
            return Ok(None);
        };
        let (provider, resource) = self.cached_resource_with_provider(resource_id).await?;
        match (provider, resource.kind.as_str()) {
            (DetectedProvider::Docker(client), "container") => Ok(Some(FileTarget::Docker {
                client,
                id: resource_id.to_owned(),
            })),
            (DetectedProvider::Proxmox, "lxc") => {
                let (_, vmid) = parse_proxmox_resource(&resource)?;
                Ok(Some(FileTarget::Lxc { vmid }))
            }
            _ => Err("files are only available for Docker containers, Proxmox LXC containers, and the host".to_owned()),
        }
    }

    pub async fn remove_docker_container(
        &self,
        resource_id: &str,
        force: bool,
    ) -> Result<Option<VirtualizationSnapshot>, String> {
        let client = self.docker_client().await?;
        let provider = DetectedProvider::Docker(client.clone());
        let (_, resource) = self.cached_resource_with_provider(resource_id).await?;
        if resource.kind != "container" {
            return Err("only Docker containers can be removed".to_owned());
        }
        client.remove_container(resource_id, force).await?;
        tokio::time::sleep(Duration::from_millis(600)).await;
        match collect_snapshot(&provider).await {
            Ok(snapshot) => {
                self.store_snapshot(&snapshot).await;
                Ok(Some(snapshot))
            }
            Err(err) => {
                tracing::warn!(error = %err, "failed to refresh virtualization after container removal");
                Ok(None)
            }
        }
    }

    pub async fn docker_logs(&self, resource_id: &str, tail: u32) -> Result<String, String> {
        let client = self.docker_client().await?;
        let (_, resource) = self.cached_resource_with_provider(resource_id).await?;
        if resource.kind != "container" {
            return Err("logs are only available for Docker containers".to_owned());
        }
        client.logs(resource_id, tail).await
    }

    pub async fn perform_action(
        &self,
        resource_id: &str,
        action: ResourceAction,
    ) -> Result<Option<VirtualizationSnapshot>, String> {
        let (provider, resource) = self.cached_resource_with_provider(resource_id).await?;
        perform_provider_action(&provider, &resource, action).await?;

        // Give the provider a brief moment to settle, then report fresh state.
        tokio::time::sleep(Duration::from_millis(600)).await;
        match collect_snapshot(&provider).await {
            Ok(snapshot) => {
                self.store_snapshot(&snapshot).await;
                Ok(Some(snapshot))
            }
            Err(err) => {
                tracing::warn!(error = %err, "failed to refresh virtualization after action");
                Ok(None)
            }
        }
    }
}

impl Default for VirtualizationManager {
    fn default() -> Self {
        Self::new()
    }
}

fn push_info(fields: &mut Vec<VirtualizationInfoField>, label: &str, value: &str) {
    let value = value.trim();
    if value.is_empty() || fields.iter().any(|field| field.label == label) {
        return;
    }
    fields.push(VirtualizationInfoField {
        label: label.to_owned(),
        value: value.to_owned(),
    });
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn parse_proxmox_resource(resource: &VirtualResource) -> Result<(String, u32), String> {
    if let Some(vmid) = resource.vmid {
        let resource_type = if resource.kind == "lxc" {
            "lxc"
        } else {
            "qemu"
        };
        return Ok((resource_type.to_owned(), vmid));
    }
    let mut parts = resource.id.split('-');
    let resource_type = match parts.next() {
        Some("qemu") => "qemu",
        Some("lxc") => "lxc",
        _ => return Err(format!("invalid Proxmox resource id: {}", resource.id)),
    };
    let vmid = parts
        .next()
        .and_then(|value| value.parse::<u32>().ok())
        .ok_or_else(|| format!("invalid Proxmox resource id: {}", resource.id))?;
    Ok((resource_type.to_owned(), vmid))
}

// Keep the timestamp helper available on all platforms for deterministic tests.
#[allow(dead_code)]
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proxmox_resource_ids() {
        let resource = VirtualResource {
            id: "qemu-100".to_owned(),
            name: "test".to_owned(),
            kind: "vm".to_owned(),
            state: ResourceState::Running,
            status: None,
            cpu_percent: None,
            memory_used_bytes: None,
            memory_total_bytes: None,
            disk_used_bytes: None,
            disk_total_bytes: None,
            uptime_seconds: None,
            node: Some("pve".to_owned()),
            image: None,
            vmid: None,
            ports: Vec::new(),
        };
        assert_eq!(
            parse_proxmox_resource(&resource).unwrap(),
            ("qemu".to_owned(), 100)
        );
    }

    #[test]
    fn applies_docker_stats() {
        let mut resource = VirtualResource {
            id: "abc".to_owned(),
            name: "web".to_owned(),
            kind: "container".to_owned(),
            state: ResourceState::Running,
            status: None,
            cpu_percent: None,
            memory_used_bytes: None,
            memory_total_bytes: None,
            disk_used_bytes: None,
            disk_total_bytes: None,
            uptime_seconds: None,
            node: None,
            image: None,
            vmid: None,
            ports: Vec::new(),
        };
        let stats = serde_json::json!({
            "cpu_stats": {
                "cpu_usage": { "total_usage": 200_000_000u64 },
                "system_cpu_usage": 2_000_000_000u64,
                "online_cpus": 2
            },
            "precpu_stats": {
                "cpu_usage": { "total_usage": 100_000_000u64 },
                "system_cpu_usage": 1_000_000_000u64
            },
            "memory_stats": { "usage": 128 * 1024 * 1024u64, "limit": 1024 * 1024 * 1024u64 }
        });
        apply_docker_stats(&mut resource, &stats);
        assert!((resource.cpu_percent.unwrap() - 20.0).abs() < 0.01);
        assert_eq!(resource.memory_used_bytes, Some(128 * 1024 * 1024));
        assert_eq!(resource.memory_total_bytes, Some(1024 * 1024 * 1024));
    }

    #[test]
    fn parses_docker_multiplexed_and_raw_logs() {
        let mut framed = Vec::new();
        framed.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 5]);
        framed.extend_from_slice(b"hello");
        framed.extend_from_slice(&[2, 0, 0, 0, 0, 0, 0, 6]);
        framed.extend_from_slice(b" world");
        assert_eq!(parse_docker_logs(&framed), "hello world");
        assert_eq!(parse_docker_logs(b"raw tty output\n"), "raw tty output\n");
    }

    #[test]
    fn docker_create_body_maps_binds_ports_env_and_command() {
        let config = DockerContainerConfig {
            image: "code-server:latest".to_owned(),
            name: Some("dev".to_owned()),
            binds: vec!["/srv/rust:/home/coder/rust".to_owned()],
            ports: vec!["127.0.0.1:8080:8080".to_owned(), "5353:53/udp".to_owned()],
            env: vec!["TZ=UTC".to_owned()],
            command: vec!["--auth".to_owned(), "none".to_owned()],
        };
        let body = docker_create_body(&config).unwrap();
        assert_eq!(body["Image"], "code-server:latest");
        assert_eq!(body["Env"], serde_json::json!(["TZ=UTC"]));
        assert_eq!(body["Cmd"], serde_json::json!(["--auth", "none"]));
        assert_eq!(
            body["HostConfig"]["Binds"],
            serde_json::json!(["/srv/rust:/home/coder/rust"])
        );
        assert_eq!(
            body["HostConfig"]["PortBindings"]["8080/tcp"][0],
            serde_json::json!({ "HostIp": "127.0.0.1", "HostPort": "8080" })
        );
        assert_eq!(
            body["HostConfig"]["PortBindings"]["53/udp"][0],
            serde_json::json!({ "HostPort": "5353" })
        );
        assert!(body["ExposedPorts"]["8080/tcp"].is_object());
        assert!(body["ExposedPorts"]["53/udp"].is_object());
        assert!(
            docker_create_body(&DockerContainerConfig {
                image: "nginx".to_owned(),
                name: None,
                binds: vec![],
                ports: vec!["notaport:80".to_owned()],
                env: vec![],
                command: vec![],
            })
            .is_err()
        );
    }

    #[test]
    fn docker_config_from_inspect_roundtrips_container_fields() {
        let inspect = serde_json::json!({
            "Name": "/dev",
            "Config": {
                "Image": "code-server:latest",
                "Env": ["TZ=UTC", "A=B"],
                "Cmd": ["--auth", "none"]
            },
            "HostConfig": {
                "Binds": ["/srv/rust:/home/coder/rust"],
                "PortBindings": {
                    "8080/tcp": [{ "HostIp": "127.0.0.1", "HostPort": "8080" }],
                    "53/udp": [{ "HostIp": "", "HostPort": "5353" }]
                }
            }
        });
        let config = docker_config_from_inspect(&inspect);
        assert_eq!(config.image, "code-server:latest");
        assert_eq!(config.name.as_deref(), Some("dev"));
        assert_eq!(config.binds, vec!["/srv/rust:/home/coder/rust"]);
        assert_eq!(config.env, vec!["TZ=UTC", "A=B"]);
        assert_eq!(config.command, vec!["--auth", "none"]);
        assert!(config.ports.contains(&"127.0.0.1:8080:8080".to_owned()));
        assert!(config.ports.contains(&"5353:53/udp".to_owned()));
        let rebuilt = docker_create_body(&config).unwrap();
        assert_eq!(rebuilt["Image"], "code-server:latest");
    }

    #[test]
    fn split_container_path_requires_absolute_file() {
        assert_eq!(
            split_container_path("/etc/hosts").unwrap(),
            ("/etc", "hosts")
        );
        assert_eq!(split_container_path("/file").unwrap(), ("/", "file"));
        assert!(split_container_path("/").is_err());
        assert!(split_container_path("relative/path").is_err());
        assert!(split_container_path("/etc/").is_err() == false);
        assert!(split_container_path("/etc/..").is_err());
    }

    #[tokio::test]
    async fn host_file_operations_create_read_write_transfer_delete() {
        let root = std::env::temp_dir().join(format!(
            "managez-file-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let manager = VirtualizationManager::new();
        let root_str = root.to_string_lossy().into_owned();
        manager.file_create(None, &root_str, true).await.unwrap();
        let file = root.join("hello.txt").to_string_lossy().into_owned();
        manager.file_create(None, &file, false).await.unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(b"hello");
        manager.file_write(None, &file, &encoded).await.unwrap();
        let entries = manager.file_list(None, &root_str).await.unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "hello.txt");
        assert_eq!(entries[0].size, 5);
        assert_eq!(manager.file_read(None, &file).await.unwrap(), encoded);
        let copy = root.join("copy.txt").to_string_lossy().into_owned();
        manager
            .file_transfer(None, &file, &copy, true)
            .await
            .unwrap();
        let moved = root.join("nested").to_string_lossy().into_owned();
        manager.file_create(None, &moved, true).await.unwrap();
        let nested_copy = format!("{moved}/copy.txt");
        assert!(
            manager
                .file_transfer(None, &root_str, &nested_copy, true)
                .await
                .is_err()
        );
        manager
            .file_transfer(None, &copy, &nested_copy, false)
            .await
            .unwrap();
        assert_eq!(
            manager.file_read(None, &nested_copy).await.unwrap(),
            encoded
        );
        manager.file_delete(None, &file).await.unwrap();
        manager.file_delete(None, &moved).await.unwrap();
        manager.file_delete(None, &root_str).await.unwrap();
        assert!(manager.file_delete(None, "/").await.is_err());
    }

    #[test]
    fn parses_docker_port_bindings() {
        let inspect = serde_json::json!({
            "NetworkSettings": {
                "Ports": {
                    "8080/tcp": [{ "HostIp": "0.0.0.0", "HostPort": "18080" }],
                    "53/udp": [{ "HostIp": "127.0.0.1", "HostPort": "5353" }],
                    "9000/tcp": null
                }
            }
        });
        let ports = parse_docker_ports(&inspect);
        assert_eq!(ports.len(), 2);
        assert_eq!(ports[0].container_port, 53);
        assert_eq!(ports[0].host_port, 5353);
        assert_eq!(ports[0].protocol, "udp");
        assert_eq!(ports[1].container_port, 8080);
        assert_eq!(ports[1].host_port, 18080);
        assert_eq!(ports[1].host_ip.as_deref(), Some("0.0.0.0"));
    }

    #[test]
    fn parses_docker_images_and_drops_dangling_tags() {
        let images = parse_docker_images(&serde_json::json!([
            { "Id": "sha256:bbb", "RepoTags": ["nginx:latest", "nginx:stable"], "Size": 2048 },
            { "Id": "sha256:aaa", "RepoTags": ["<none>:<none>"], "Size": 1024 }
        ]));
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].tags, vec!["nginx:latest", "nginx:stable"]);
        assert_eq!(images[0].size_bytes, 2048);
        assert_eq!(images[1].id, "sha256:aaa");
        assert!(images[1].tags.is_empty());
    }
}
