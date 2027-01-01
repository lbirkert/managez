//! Local virtualization host detection and resource management.
//!
//! The agent looks for a Proxmox VE installation or a Docker daemon on the
//! machine it runs on and reports discovered containers/VMs back to the
//! server. This keeps virtualization hosts behind the same outbound,
//! agent-first connection as standalone machines.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

#[derive(Clone)]
struct DockerClient {
    http: reqwest::Client,
    base: String,
    endpoint: String,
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

fn provider_name(provider: &DetectedProvider) -> &'static str {
    match provider {
        DetectedProvider::Docker(_) => "docker",
        DetectedProvider::Proxmox => "proxmox",
    }
}

async fn detect_providers() -> Vec<DetectedProvider> {
    let mut providers = Vec::new();
    if let Some(client) = DockerClient::connect().await {
        providers.push(DetectedProvider::Docker(client));
    }
    if proxmox_available().await {
        providers.push(DetectedProvider::Proxmox);
    }
    providers
}

fn provider_for_resource_kind(kind: &str) -> &'static str {
    match kind {
        "container" => "docker",
        "lxc" | "vm" => "proxmox",
        _ => "",
    }
}

async fn collect_all_snapshots(providers: &[DetectedProvider]) -> Vec<VirtualizationSnapshot> {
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

async fn collect_snapshot(provider: &DetectedProvider) -> Result<VirtualizationSnapshot, String> {
    match provider {
        DetectedProvider::Docker(client) => client.collect().await,
        DetectedProvider::Proxmox => collect_proxmox().await,
    }
}

async fn perform_provider_action(
    provider: &DetectedProvider,
    resource: &VirtualResource,
    action: ResourceAction,
) -> Result<(), String> {
    match provider {
        DetectedProvider::Docker(client) => client.perform_action(&resource.id, action).await,
        DetectedProvider::Proxmox => perform_proxmox_action(resource, action).await,
    }
}

impl DockerClient {
    async fn connect() -> Option<Self> {
        let endpoints = docker_endpoints();
        for endpoint in endpoints {
            if let Some(client) = Self::from_endpoint(&endpoint).await {
                tracing::info!(%endpoint, "detected Docker endpoint");
                return Some(client);
            }
        }
        tracing::debug!("no reachable Docker endpoint found");
        None
    }

    async fn from_endpoint(endpoint: &str) -> Option<Self> {
        let (http, base) = if let Some(path) = endpoint.strip_prefix("unix://") {
            #[cfg(unix)]
            {
                let client = reqwest::Client::builder()
                    .unix_socket(path)
                    .timeout(Duration::from_secs(2))
                    .build()
                    .ok()?;
                (client, "http://localhost".to_owned())
            }
            #[cfg(not(unix))]
            {
                let _ = path;
                return None;
            }
        } else if let Some(rest) = endpoint.strip_prefix("tcp://") {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(2))
                .build()
                .ok()?;
            (client, format!("http://{rest}"))
        } else {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(2))
                .build()
                .ok()?;
            (client, endpoint.trim_end_matches('/').to_owned())
        };
        let client = Self {
            http,
            base,
            endpoint: endpoint.to_owned(),
        };
        match client.get_json("/version").await {
            Ok(_) => Some(client),
            Err(_) => None,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    async fn get_json(&self, path: &str) -> Result<Value, String> {
        let response = self
            .http
            .get(self.url(path))
            .timeout(Duration::from_secs(3))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if !response.status().is_success() {
            return Err(format!("Docker API returned {}", response.status()));
        }
        response.json().await.map_err(|err| err.to_string())
    }

    async fn collect(&self) -> Result<VirtualizationSnapshot, String> {
        let version_json = self.get_json("/version").await.ok();
        let version = version_json
            .as_ref()
            .and_then(|value| value["Version"].as_str().map(str::to_owned));
        let info = self.collect_info(version_json.as_ref()).await;
        let containers = self
            .get_json("/containers/json?all=true")
            .await
            .map_err(|err| format!("failed to list containers: {err}"))?;
        let items = containers
            .as_array()
            .ok_or_else(|| "unexpected Docker container list response".to_owned())?;

        let mut resources = futures_util::stream::iter(items.iter().cloned())
            .map(|item| {
                let client = self.clone();
                async move { client.collect_container(&item).await }
            })
            .buffer_unordered(6)
            .filter_map(|resource| async move { resource })
            .collect::<Vec<_>>()
            .await;

        resources.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        Ok(VirtualizationSnapshot {
            provider: "docker".to_owned(),
            provider_version: version,
            info,
            resources,
        })
    }

    async fn collect_container(&self, item: &Value) -> Option<VirtualResource> {
        let full_id = item["Id"].as_str()?;
        let state_raw = item["State"].as_str().unwrap_or("unknown");
        let state = match state_raw {
            "running" => ResourceState::Running,
            "paused" => ResourceState::Paused,
            "exited" | "created" | "dead" | "removing" => ResourceState::Stopped,
            _ => ResourceState::Unknown,
        };
        let name = item["Names"]
            .as_array()
            .and_then(|names| names.first())
            .and_then(Value::as_str)
            .map(|name| name.trim_start_matches('/').to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| full_id.chars().take(12).collect());
        let image = item["Image"].as_str().map(str::to_owned);
        let status = item["Status"].as_str().map(str::to_owned);

        let mut resource = VirtualResource {
            id: full_id.to_owned(),
            name,
            kind: "container".to_owned(),
            state,
            status,
            cpu_percent: None,
            memory_used_bytes: None,
            memory_total_bytes: None,
            disk_used_bytes: None,
            disk_total_bytes: None,
            uptime_seconds: None,
            node: None,
            image,
            vmid: None,
            ports: Vec::new(),
        };

        if state == ResourceState::Running {
            if let Ok(stats) = self
                .get_json(&format!("/containers/{full_id}/stats?stream=false"))
                .await
            {
                apply_docker_stats(&mut resource, &stats);
            }
        }
        if let Ok(inspect) = self
            .get_json(&format!("/containers/{full_id}/json?size=1"))
            .await
        {
            apply_docker_inspect(&mut resource, &inspect);
        }
        Some(resource)
    }

    async fn collect_info(&self, version_json: Option<&Value>) -> Vec<VirtualizationInfoField> {
        let mut fields = Vec::new();
        push_info(&mut fields, "Endpoint", &self.endpoint);
        if let Some(value) = version_json
            .and_then(|value| value["ApiVersion"].as_str())
            .filter(|value| !value.is_empty())
        {
            push_info(&mut fields, "API version", value);
        }
        if let Ok(info) = self.get_json("/info").await {
            if let Some(value) = info["OperatingSystem"].as_str().filter(|v| !v.is_empty()) {
                push_info(&mut fields, "Operating system", value);
            }
            if let Some(value) = info["Architecture"].as_str().filter(|v| !v.is_empty()) {
                push_info(&mut fields, "Architecture", value);
            }
            if let Some(value) = info["KernelVersion"].as_str().filter(|v| !v.is_empty()) {
                push_info(&mut fields, "Kernel version", value);
            }
            if let Some(value) = info["Driver"].as_str().filter(|v| !v.is_empty()) {
                push_info(&mut fields, "Storage driver", value);
            }
            if let Some(value) = info["DockerRootDir"].as_str().filter(|v| !v.is_empty()) {
                push_info(&mut fields, "Docker root dir", value);
            }
            if let Some(cpus) = info["NCPU"].as_u64() {
                push_info(&mut fields, "CPUs", &cpus.to_string());
            }
            if let Some(memory) = info["MemTotal"].as_u64().filter(|value| *value > 0) {
                push_info(&mut fields, "Memory", &format_bytes(memory));
            }
            if let Some(count) = info["Containers"].as_u64() {
                let running = info["ContainersRunning"].as_u64().unwrap_or(0);
                push_info(
                    &mut fields,
                    "Containers",
                    &format!("{running} running / {count} total"),
                );
            }
        }
        fields
    }

    async fn list_images(&self) -> Result<Vec<DockerImage>, String> {
        let value = self
            .get_json("/images/json")
            .await
            .map_err(|err| format!("failed to list Docker images: {err}"))?;
        Ok(parse_docker_images(&value))
    }

    async fn create_container(
        &self,
        config: &DockerContainerConfig,
        replace_id: Option<&str>,
    ) -> Result<String, String> {
        let mut config = config.clone();
        config.image = config.image.trim().to_owned();
        if config.image.is_empty() {
            return Err("an image is required".to_owned());
        }
        let mut old = None;
        if let Some(old_id) = replace_id {
            let inspect = self
                .get_json(&format!("/containers/{old_id}/json"))
                .await
                .map_err(|err| format!("could not inspect existing container: {err}"))?;
            let old_name = inspect["Name"]
                .as_str()
                .map(|name| name.trim_start_matches('/').to_owned())
                .filter(|name| !name.is_empty())
                .ok_or_else(|| "existing container is missing its name".to_owned())?;
            if config
                .name
                .as_deref()
                .map(str::trim)
                .unwrap_or_default()
                .is_empty()
            {
                config.name = Some(old_name.clone());
            }
            old = Some((
                old_id.to_owned(),
                old_name,
                inspect["State"]["Running"].as_bool().unwrap_or(false),
            ));
        }
        let body = docker_create_body(&config)?;
        let desired_name = config
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);

        // Keep the old container alive until its replacement exists so a bad
        // image or configuration never destroys it.
        let mut backup_name = None;
        if let (Some(old_id), Some(old_name), Some(name)) = (
            replace_id,
            old.as_ref().map(|old| old.1.as_str()),
            desired_name.as_deref(),
        ) {
            if old_name == name {
                let backup = format!("{old_name}-managez-old-{}", now_epoch());
                self.rename_container(old_id, &backup).await?;
                backup_name = Some(backup);
            }
        }

        let created_id = match self
            .create_container_with_pull(&body, desired_name.as_deref(), &config.image)
            .await
        {
            Ok(id) => id,
            Err(err) => {
                if let (Some(old_id), Some((_, old_name, _))) = (replace_id, old.as_ref()) {
                    if backup_name.is_some() {
                        let _ = self.rename_container(old_id, old_name).await;
                    }
                }
                return Err(err);
            }
        };
        if let Some((old_id, old_name, running)) = old {
            if running {
                let stop = self
                    .http
                    .post(self.url(&format!("/containers/{old_id}/stop?t=10")))
                    .timeout(Duration::from_secs(30))
                    .send()
                    .await;
                let stopped = match stop {
                    Ok(response) => {
                        response.status().is_success() || response.status().as_u16() == 304
                    }
                    Err(err) => {
                        return Err(format!("could not stop container before update: {err}"));
                    }
                };
                if !stopped {
                    let _ = self.remove_container(&created_id, true).await;
                    if backup_name.is_some() {
                        let _ = self.rename_container(&old_id, &old_name).await;
                        let _ = self
                            .http
                            .post(self.url(&format!("/containers/{old_id}/start")))
                            .timeout(Duration::from_secs(30))
                            .send()
                            .await;
                    }
                    return Err("could not stop container before update".to_owned());
                }
            }
            if let Err(err) = self.remove_container(&old_id, true).await {
                let _ = self.remove_container(&created_id, true).await;
                if backup_name.is_some() {
                    let _ = self.rename_container(&old_id, &old_name).await;
                    let _ = self
                        .http
                        .post(self.url(&format!("/containers/{old_id}/start")))
                        .timeout(Duration::from_secs(30))
                        .send()
                        .await;
                }
                return Err(err);
            }
            if running {
                match self
                    .http
                    .post(self.url(&format!("/containers/{created_id}/start")))
                    .timeout(Duration::from_secs(30))
                    .send()
                    .await
                {
                    Ok(response)
                        if response.status().is_success() || response.status().as_u16() == 304 => {}
                    Ok(response) => tracing::warn!(
                        status = %response.status(),
                        "updated container did not restart automatically"
                    ),
                    Err(err) => tracing::warn!(
                        error = %err,
                        "updated container did not restart automatically"
                    ),
                }
            }
        }
        Ok(created_id)
    }

    async fn create_container_with_pull(
        &self,
        body: &Value,
        name: Option<&str>,
        image: &str,
    ) -> Result<String, String> {
        let mut response = self.create_container_request(body, name).await?;
        if response.status().as_u16() == 404 {
            self.pull_image(image).await?;
            response = self.create_container_request(body, name).await?;
        }
        let status = response.status();
        if !status.is_success() {
            let response_body = response.text().await.unwrap_or_default();
            return Err(format!(
                "Docker could not create container: {status}: {response_body}"
            ));
        }
        let created: Value = response
            .json()
            .await
            .map_err(|err| format!("invalid Docker create response: {err}"))?;
        created["Id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| "Docker did not return a container id".to_owned())
    }

    async fn rename_container(&self, resource_id: &str, name: &str) -> Result<(), String> {
        let response = self
            .http
            .post(self.url(&format!("/containers/{resource_id}/rename")))
            .query(&[("name", name)])
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|err| format!("could not rename container: {err}"))?;
        let status = response.status();
        if status.is_success() || status.as_u16() == 204 {
            Ok(())
        } else {
            let body = response.text().await.unwrap_or_default();
            Err(format!(
                "Docker could not rename container: {status}: {body}"
            ))
        }
    }

    async fn create_container_request(
        &self,
        body: &Value,
        name: Option<&str>,
    ) -> Result<reqwest::Response, String> {
        let mut request = self
            .http
            .post(self.url("/containers/create"))
            .timeout(Duration::from_secs(30))
            .json(body);
        if let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) {
            request = request.query(&[("name", name)]);
        }
        request.send().await.map_err(|err| err.to_string())
    }

    async fn inspect_container_config(
        &self,
        resource_id: &str,
    ) -> Result<DockerContainerConfig, String> {
        let value = self
            .get_json(&format!("/containers/{resource_id}/json"))
            .await?;
        Ok(docker_config_from_inspect(&value))
    }

    async fn exec(
        &self,
        resource_id: &str,
        script: &str,
        args: &[&str],
    ) -> Result<(i32, String), String> {
        let mut command = vec![
            "sh".to_owned(),
            "-c".to_owned(),
            script.to_owned(),
            "sh".to_owned(),
        ];
        command.extend(args.iter().map(|arg| (*arg).to_owned()));
        let created = self
            .http
            .post(self.url(&format!("/containers/{resource_id}/exec")))
            .timeout(Duration::from_secs(10))
            .json(&json!({
                "AttachStdout": true,
                "AttachStderr": true,
                "Tty": false,
                "Cmd": command,
            }))
            .send()
            .await
            .map_err(|err| format!("could not create exec: {err}"))?;
        let status = created.status();
        let value: Value = created
            .json()
            .await
            .map_err(|err| format!("invalid exec response: {err}"))?;
        if !status.is_success() {
            return Err(format!("Docker exec failed: {status}: {value}"));
        }
        let exec_id = value["Id"]
            .as_str()
            .ok_or_else(|| "Docker did not return an exec id".to_owned())?;
        let started = self
            .http
            .post(self.url(&format!("/exec/{exec_id}/start")))
            .timeout(Duration::from_secs(30))
            .json(&json!({ "Detach": false, "Tty": false }))
            .send()
            .await
            .map_err(|err| format!("could not start exec: {err}"))?;
        let status = started.status();
        let bytes = started
            .bytes()
            .await
            .map_err(|err| format!("could not read exec output: {err}"))?;
        if !status.is_success() {
            return Err(format!(
                "Docker exec failed: {status}: {}",
                String::from_utf8_lossy(&bytes)
            ));
        }
        let mut exit_code = 0i32;
        if let Ok(inspect) = self.get_json(&format!("/exec/{exec_id}/json")).await {
            exit_code = inspect["ExitCode"].as_i64().unwrap_or(0) as i32;
        }
        Ok((exit_code, parse_docker_logs(&bytes)))
    }

    async fn archive_get(&self, resource_id: &str, path: &str) -> Result<Vec<u8>, String> {
        let response = self
            .http
            .get(self.url(&format!("/containers/{resource_id}/archive")))
            .query(&[("path", path)])
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|err| format!("could not read container archive: {err}"))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|err| format!("could not read container archive: {err}"))?;
        if !status.is_success() {
            return Err(format!(
                "Docker archive returned {status}: {}",
                String::from_utf8_lossy(&bytes)
            ));
        }
        Ok(bytes.to_vec())
    }

    async fn archive_put(
        &self,
        resource_id: &str,
        parent: &str,
        name: &str,
        data: &[u8],
    ) -> Result<(), String> {
        if name.is_empty() || name == "." || name == ".." || name.contains('/') {
            return Err("invalid file name".to_owned());
        }
        let mut tar_bytes = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_bytes);
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_mtime(now_epoch());
            header
                .set_path(name)
                .map_err(|err| format!("invalid file name: {err}"))?;
            header.set_cksum();
            builder
                .append(&header, data)
                .map_err(|err| err.to_string())?;
            builder.finish().map_err(|err| err.to_string())?;
        }
        let response = self
            .http
            .put(self.url(&format!("/containers/{resource_id}/archive")))
            .query(&[("path", parent)])
            .header(reqwest::header::CONTENT_TYPE, "application/x-tar")
            .body(tar_bytes)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|err| format!("could not write container file: {err}"))?;
        let status = response.status();
        if status.is_success() {
            Ok(())
        } else {
            let body = response.text().await.unwrap_or_default();
            Err(format!("Docker archive upload returned {status}: {body}"))
        }
    }

    async fn file_list(&self, resource_id: &str, path: &str) -> Result<Vec<FileEntry>, String> {
        let script = r#"cd -- "$1" 2>/dev/null || { echo 'path not found' >&2; exit 1; }
for f in * .[!.]* ..?*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  if [ -d "$f" ] && [ ! -L "$f" ]; then t=d; else t=f; fi
  s=0
  if [ -f "$f" ]; then s=$(wc -c < "$f" 2>/dev/null || echo 0); fi
  m=$(date -r "$f" +%s 2>/dev/null || echo 0)
  printf '%s\t%s\t%s\t%s\n' "$t" "$s" "$m" "$f"
done"#;
        let (code, output) = self.exec(resource_id, script, &[path]).await?;
        if code != 0 {
            return Err(if output.trim().is_empty() {
                format!("could not list container path: {path}")
            } else {
                output.trim().to_owned()
            });
        }
        let mut entries = Vec::new();
        for line in output.lines() {
            let mut parts = line.splitn(4, '\t');
            let kind = parts.next().unwrap_or("f");
            let size = parts
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let modified = parts
                .next()
                .and_then(|v| v.parse::<i64>().ok())
                .filter(|v| *v > 0);
            let Some(name) = parts.next() else { continue };
            if name.is_empty() {
                continue;
            }
            let entry_path = join_container_path(path, name);
            entries.push(FileEntry {
                name: name.to_owned(),
                path: entry_path,
                is_dir: kind == "d",
                size,
                modified,
            });
        }
        entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(entries)
    }

    async fn file_read(&self, resource_id: &str, path: &str) -> Result<Vec<u8>, String> {
        let bytes = self.archive_get(resource_id, path).await?;
        let mut archive = tar::Archive::new(Cursor::new(bytes));
        let entries = archive.entries().map_err(|err| err.to_string())?;
        for entry in entries {
            let mut entry = entry.map_err(|err| err.to_string())?;
            if entry.header().entry_type().is_dir() {
                return Err("path is a directory".to_owned());
            }
            let mut data = Vec::new();
            entry
                .by_ref()
                .take(4 * 1024 * 1024 + 1)
                .read_to_end(&mut data)
                .map_err(|err| err.to_string())?;
            if data.len() > 4 * 1024 * 1024 {
                return Err("file is too large to open in the editor (max 4 MB)".to_owned());
            }
            return Ok(data);
        }
        Err("file not found".to_owned())
    }

    async fn file_write(&self, resource_id: &str, path: &str, data: &[u8]) -> Result<(), String> {
        let (parent, name) = split_container_path(path)?;
        self.archive_put(resource_id, parent, name, data).await
    }

    async fn file_create_file(&self, resource_id: &str, path: &str) -> Result<(), String> {
        let script =
            r#"if [ -e "$1" ] || [ -L "$1" ]; then echo 'path already exists' >&2; exit 1; fi"#;
        let (code, output) = self.exec(resource_id, script, &[path]).await?;
        if code != 0 {
            return Err(output.trim().to_owned());
        }
        self.file_write(resource_id, path, b"").await
    }

    async fn file_mkdir(&self, resource_id: &str, path: &str) -> Result<(), String> {
        let script = r#"if [ -e "$1" ] || [ -L "$1" ]; then echo 'path already exists' >&2; exit 1; fi
mkdir -p -- "$1""#;
        let (code, output) = self.exec(resource_id, script, &[path]).await?;
        if code != 0 {
            return Err(if output.trim().is_empty() {
                "could not create directory".to_owned()
            } else {
                output.trim().to_owned()
            });
        }
        Ok(())
    }

    async fn file_delete(&self, resource_id: &str, path: &str) -> Result<(), String> {
        if path.trim() == "/" || path.trim().is_empty() {
            return Err("refusing to delete the root directory".to_owned());
        }
        let script = r#"if [ ! -e "$1" ] && [ ! -L "$1" ]; then echo 'path does not exist' >&2; exit 1; fi
rm -rf -- "$1""#;
        let (code, output) = self.exec(resource_id, script, &[path]).await?;
        if code != 0 {
            return Err(if output.trim().is_empty() {
                "could not delete path".to_owned()
            } else {
                output.trim().to_owned()
            });
        }
        Ok(())
    }

    async fn file_transfer(
        &self,
        resource_id: &str,
        from_path: &str,
        to_path: &str,
        copy: bool,
    ) -> Result<(), String> {
        if copy {
            let from = join_container_path("/", from_path.trim_start_matches('/'));
            let to = join_container_path("/", to_path.trim_start_matches('/'));
            if to.starts_with(&format!("{from}/")) {
                return Err("cannot copy a path into itself".to_owned());
            }
        }
        let script = if copy {
            r#"if [ ! -e "$1" ] && [ ! -L "$1" ]; then echo 'source does not exist' >&2; exit 1; fi
cp -a -- "$1" "$2""#
        } else {
            r#"if [ ! -e "$1" ] && [ ! -L "$1" ]; then echo 'source does not exist' >&2; exit 1; fi
mv -- "$1" "$2""#
        };
        let (code, output) = self
            .exec(resource_id, script, &[from_path, to_path])
            .await?;
        if code != 0 {
            return Err(if output.trim().is_empty() {
                "could not transfer path".to_owned()
            } else {
                output.trim().to_owned()
            });
        }
        Ok(())
    }

    async fn pull_image(&self, image: &str) -> Result<(), String> {
        let response = self
            .http
            .post(self.url("/images/create"))
            .query(&[("fromImage", image)])
            .timeout(Duration::from_secs(600))
            .send()
            .await
            .map_err(|err| format!("could not pull Docker image: {err}"))?;
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!("Docker image pull failed: {status}: {body}"));
        }
        for line in body.lines() {
            if let Ok(value) = serde_json::from_str::<Value>(line) {
                if let Some(error) = value["error"].as_str().filter(|error| !error.is_empty()) {
                    return Err(format!("Docker image pull failed: {error}"));
                }
            }
        }
        Ok(())
    }

    async fn remove_container(&self, resource_id: &str, force: bool) -> Result<(), String> {
        let url = self.url(&format!("/containers/{resource_id}"));
        let response = self
            .http
            .delete(url)
            .query(&[("force", if force { "true" } else { "false" })])
            .timeout(Duration::from_secs(45))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if response.status().is_success() {
            Ok(())
        } else {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            Err(format!(
                "Docker could not remove container: {status}: {body}"
            ))
        }
    }

    async fn logs(&self, resource_id: &str, tail: u32) -> Result<String, String> {
        let response = self
            .http
            .get(self.url(&format!("/containers/{resource_id}/logs")))
            .query(&[
                ("stdout", "1"),
                ("stderr", "1"),
                ("tail", &tail.to_string()),
                ("timestamps", "0"),
            ])
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|err| format!("failed to read Docker logs: {err}"))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|err| format!("failed to read Docker logs: {err}"))?;
        if !status.is_success() {
            return Err(format!(
                "Docker logs returned {status}: {}",
                String::from_utf8_lossy(&bytes)
            ));
        }
        Ok(parse_docker_logs(&bytes))
    }

    async fn perform_action(
        &self,
        resource_id: &str,
        action: ResourceAction,
    ) -> Result<(), String> {
        let verb = match action {
            ResourceAction::Start => "start",
            ResourceAction::Stop => "stop",
            ResourceAction::Restart => "restart",
        };
        let mut url = self.url(&format!("/containers/{resource_id}/{verb}"));
        if matches!(action, ResourceAction::Stop) {
            url.push_str("?t=10");
        }
        let response = self
            .http
            .post(url)
            .timeout(Duration::from_secs(45))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if response.status().is_success() {
            Ok(())
        } else {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            Err(format!("Docker API returned {status}: {body}"))
        }
    }
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn join_container_path(parent: &str, name: &str) -> String {
    let parent = parent.trim_end_matches('/');
    if parent.is_empty() {
        format!("/{name}")
    } else {
        format!("{parent}/{name}")
    }
}

fn split_container_path(path: &str) -> Result<(&str, &str), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "/" || !trimmed.starts_with('/') {
        return Err("path must be an absolute file path".to_owned());
    }
    let trimmed = trimmed.trim_end_matches('/');
    let (parent, name) = trimmed
        .rsplit_once('/')
        .ok_or_else(|| "invalid path".to_owned())?;
    let parent = if parent.is_empty() { "/" } else { parent };
    if name.is_empty() || name == "." || name == ".." {
        return Err("invalid file name".to_owned());
    }
    Ok((parent, name))
}

fn docker_create_body(config: &DockerContainerConfig) -> Result<Value, String> {
    let mut exposed = Map::new();
    let mut bindings = Map::new();
    for port in config
        .ports
        .iter()
        .map(|port| port.trim())
        .filter(|port| !port.is_empty())
    {
        let parts: Vec<&str> = port.split(':').collect();
        let (host_part, container_part) = match parts.as_slice() {
            [container] => (String::new(), (*container).to_owned()),
            [host, container] => ((*host).to_owned(), (*container).to_owned()),
            [ip, host, container] => (format!("{ip}:{host}"), (*container).to_owned()),
            _ => return Err(format!("invalid port mapping: {port}")),
        };
        let (container_num, proto) = match container_part.split_once('/') {
            Some((num, proto)) => (num, proto),
            None => (container_part.as_str(), "tcp"),
        };
        let container_port: u16 = container_num
            .parse()
            .map_err(|_| format!("invalid container port: {port}"))?;
        let proto = proto.to_lowercase();
        if proto != "tcp" && proto != "udp" {
            return Err(format!("invalid port protocol: {port}"));
        }
        let key = format!("{container_port}/{proto}");
        exposed.entry(key.clone()).or_insert_with(|| json!({}));
        if host_part.is_empty() {
            continue;
        }
        let (host_ip, host_port) = match host_part.rsplit_once(':') {
            Some((ip, host_num)) => (Some(ip.to_owned()), host_num.to_owned()),
            None => (None, host_part.clone()),
        };
        let host_port: u16 = host_port
            .parse()
            .map_err(|_| format!("invalid host port: {port}"))?;
        let mut binding = json!({ "HostPort": host_port.to_string() });
        if let Some(ip) = host_ip.filter(|ip| !ip.is_empty()) {
            binding["HostIp"] = json!(ip);
        }
        bindings
            .entry(key)
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .expect("port bindings are arrays")
            .push(binding);
    }
    let mut body = json!({
        "Image": config.image,
        "Tty": true,
        "OpenStdin": true,
    });
    let env: Vec<String> = config
        .env
        .iter()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .collect();
    if !env.is_empty() {
        body["Env"] = json!(env);
    }
    let command: Vec<String> = config
        .command
        .iter()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .collect();
    if !command.is_empty() {
        body["Cmd"] = json!(command);
    }
    if !exposed.is_empty() {
        body["ExposedPorts"] = Value::Object(exposed);
    }
    let binds: Vec<String> = config
        .binds
        .iter()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .collect();
    if !binds.is_empty() || !bindings.is_empty() {
        let mut host_config = Map::new();
        if !binds.is_empty() {
            host_config.insert("Binds".to_owned(), json!(binds));
        }
        if !bindings.is_empty() {
            host_config.insert("PortBindings".to_owned(), Value::Object(bindings));
        }
        body["HostConfig"] = Value::Object(host_config);
    }
    Ok(body)
}

fn docker_config_from_inspect(value: &Value) -> DockerContainerConfig {
    let image = value["Config"]["Image"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let name = value["Name"]
        .as_str()
        .map(|name| name.trim_start_matches('/').to_owned())
        .filter(|name| !name.is_empty());
    let binds = value["HostConfig"]["Binds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|bind| bind.as_str().map(str::to_owned))
        .collect();
    let env = value["Config"]["Env"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.as_str().map(str::to_owned))
        .collect();
    let command = value["Config"]["Cmd"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.as_str().map(str::to_owned))
        .collect();
    let mut ports = Vec::new();
    if let Some(bindings) = value["HostConfig"]["PortBindings"].as_object() {
        for (container, values) in bindings {
            let container = container.trim_end_matches("/tcp");
            for binding in values.as_array().into_iter().flatten() {
                let host_port = binding["HostPort"].as_str().unwrap_or_default();
                let host_ip = binding["HostIp"].as_str().unwrap_or_default();
                if host_port.is_empty() {
                    continue;
                }
                if host_ip.is_empty() {
                    ports.push(format!("{host_port}:{container}"));
                } else {
                    ports.push(format!("{host_ip}:{host_port}:{container}"));
                }
            }
        }
    }
    DockerContainerConfig {
        image,
        name,
        binds,
        ports,
        env,
        command,
    }
}

fn host_file_list(path: &str) -> Result<Vec<FileEntry>, String> {
    let dir = PathBuf::from(path);
    let mut entries = Vec::new();
    for item in std::fs::read_dir(&dir).map_err(|err| err.to_string())? {
        let item = item.map_err(|err| err.to_string())?;
        let name = item.file_name().to_string_lossy().into_owned();
        let entry_path = item.path().to_string_lossy().into_owned();
        let metadata = match item.metadata() {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64);
        entries.push(FileEntry {
            name,
            path: entry_path,
            is_dir: metadata.is_dir(),
            size: if metadata.is_dir() { 0 } else { metadata.len() },
            modified,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

fn copy_path(from: &Path, to: &Path) -> Result<(), String> {
    let metadata = std::fs::symlink_metadata(from).map_err(|err| err.to_string())?;
    if metadata.is_dir() {
        std::fs::create_dir_all(to).map_err(|err| err.to_string())?;
        for entry in std::fs::read_dir(from).map_err(|err| err.to_string())? {
            let entry = entry.map_err(|err| err.to_string())?;
            copy_path(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        std::fs::copy(from, to).map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn parse_docker_images(value: &Value) -> Vec<DockerImage> {
    let mut images: Vec<DockerImage> = value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let id = item["Id"].as_str()?.to_owned();
            let tags = item["RepoTags"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|tag| tag.as_str())
                .filter(|tag| !tag.is_empty() && *tag != "<none>:<none>")
                .map(str::to_owned)
                .collect::<Vec<_>>();
            Some(DockerImage {
                id,
                tags,
                size_bytes: item["Size"].as_u64().unwrap_or(0),
            })
        })
        .collect();
    images.sort_by(|a, b| {
        let a_name = a.tags.first().map(String::as_str).unwrap_or(&a.id);
        let b_name = b.tags.first().map(String::as_str).unwrap_or(&b.id);
        a_name.to_lowercase().cmp(&b_name.to_lowercase())
    });
    images
}

/// Decode Docker's log stream. Containers with a TTY return raw bytes; regular
/// containers use 8-byte multiplex frames (stream type, zero padding, BE len).
fn parse_docker_logs(bytes: &[u8]) -> String {
    const MAX_LOG_BYTES: usize = 256 * 1024;

    let mut output = Vec::new();
    let mut offset = 0usize;
    let looks_multiplexed =
        bytes.len() >= 8 && bytes[0] <= 2 && bytes[1] == 0 && bytes[2] == 0 && bytes[3] == 0;
    if looks_multiplexed {
        let mut parsed_any = false;
        while offset + 8 <= bytes.len() {
            let stream = bytes[offset];
            if stream > 2
                || bytes[offset + 1] != 0
                || bytes[offset + 2] != 0
                || bytes[offset + 3] != 0
            {
                output.clear();
                break;
            }
            let len = u32::from_be_bytes([
                bytes[offset + 4],
                bytes[offset + 5],
                bytes[offset + 6],
                bytes[offset + 7],
            ]) as usize;
            let start = offset + 8;
            let Some(end) = start.checked_add(len).filter(|end| *end <= bytes.len()) else {
                output.clear();
                break;
            };
            output.extend_from_slice(&bytes[start..end]);
            offset = end;
            parsed_any = true;
        }
        if !parsed_any {
            output.clear();
        }
    }
    if output.is_empty() && !(looks_multiplexed && offset == bytes.len() && offset > 0) {
        output.extend_from_slice(bytes);
    } else if offset < bytes.len() {
        // Preserve any trailing partial frame/raw bytes rather than dropping output.
        output.extend_from_slice(&bytes[offset..]);
    }
    if output.len() > MAX_LOG_BYTES {
        output = output.split_off(output.len() - MAX_LOG_BYTES);
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn apply_docker_stats(resource: &mut VirtualResource, stats: &Value) {
    let cpu_total = stats["cpu_stats"]["cpu_usage"]["total_usage"].as_u64();
    let cpu_prev = stats["precpu_stats"]["cpu_usage"]["total_usage"].as_u64();
    let system_total = stats["cpu_stats"]["system_cpu_usage"].as_u64();
    let system_prev = stats["precpu_stats"]["system_cpu_usage"].as_u64();
    if let (Some(cpu_total), Some(cpu_prev), Some(system_total), Some(system_prev)) =
        (cpu_total, cpu_prev, system_total, system_prev)
    {
        let cpu_delta = cpu_total.saturating_sub(cpu_prev) as f64;
        let system_delta = system_total.saturating_sub(system_prev) as f64;
        if cpu_delta > 0.0 && system_delta > 0.0 && cpu_prev > 0 {
            let online = stats["cpu_stats"]["online_cpus"]
                .as_u64()
                .filter(|value| *value > 0)
                .or_else(|| {
                    stats["cpu_stats"]["cpu_usage"]["percpu_usage"]
                        .as_array()
                        .map(|cpus| cpus.len() as u64)
                })
                .unwrap_or(1) as f64;
            resource.cpu_percent = Some(((cpu_delta / system_delta) * online * 100.0) as f32);
        }
    }

    if let (Some(usage), Some(limit)) = (
        stats["memory_stats"]["usage"].as_u64(),
        stats["memory_stats"]["limit"].as_u64(),
    ) {
        // Docker's memory usage includes page cache; keep it simple and report usage directly.
        resource.memory_used_bytes = Some(usage);
        if limit > 0 {
            resource.memory_total_bytes = Some(limit);
        }
    }
}

fn parse_docker_ports(inspect: &Value) -> Vec<ResourcePort> {
    let bindings = inspect["NetworkSettings"]["Ports"]
        .as_object()
        .or_else(|| inspect["HostConfig"]["PortBindings"].as_object());
    let Some(bindings) = bindings else {
        return Vec::new();
    };
    let mut ports = Vec::new();
    for (container_key, values) in bindings {
        let (container_raw, protocol) = container_key
            .split_once('/')
            .unwrap_or((container_key.as_str(), "tcp"));
        let Ok(container_port) = container_raw.parse::<u16>() else {
            continue;
        };
        for binding in values.as_array().into_iter().flatten() {
            let host_port = binding["HostPort"]
                .as_str()
                .and_then(|port| port.parse::<u16>().ok());
            let Some(host_port) = host_port.filter(|port| *port > 0) else {
                continue;
            };
            let host_ip = binding["HostIp"]
                .as_str()
                .map(str::trim)
                .filter(|ip| !ip.is_empty())
                .map(str::to_owned);
            ports.push(ResourcePort {
                host_ip,
                host_port,
                container_port,
                protocol: protocol.to_owned(),
            });
        }
    }
    ports.sort_by(|a, b| {
        a.host_port
            .cmp(&b.host_port)
            .then_with(|| a.container_port.cmp(&b.container_port))
            .then_with(|| a.protocol.cmp(&b.protocol))
            .then_with(|| a.host_ip.cmp(&b.host_ip))
    });
    ports.dedup();
    ports
}

fn apply_docker_inspect(resource: &mut VirtualResource, inspect: &Value) {
    resource.ports = parse_docker_ports(inspect);
    if let Some(size) = inspect["SizeRw"].as_u64() {
        resource.disk_used_bytes = Some(size);
    }
    if let Some(size) = inspect["SizeRootFs"].as_u64() {
        resource.disk_total_bytes = Some(size);
    }
    if let Some(started) = inspect["State"]["StartedAt"].as_str() {
        if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(started) {
            let age = chrono::Utc::now().signed_duration_since(parsed.with_timezone(&chrono::Utc));
            if age.num_seconds() >= 0 {
                resource.uptime_seconds = Some(age.num_seconds() as u64);
            }
        }
    }
}

async fn collect_proxmox() -> Result<VirtualizationSnapshot, String> {
    let version_value = run_proxmox_command(&["get", "/version", "--output-format", "json"])
        .await
        .ok();
    let version = version_value.as_ref().and_then(|value| {
        value["version"]
            .as_str()
            .or_else(|| value["release"].as_str())
            .map(str::to_owned)
    });
    let info = collect_proxmox_info(version_value.as_ref()).await;
    let value = run_proxmox_command(&[
        "get",
        "/cluster/resources",
        "--type",
        "vm",
        "--output-format",
        "json",
    ])
    .await
    .map_err(|err| format!("failed to list Proxmox resources: {err}"))?;
    let items = value
        .as_array()
        .ok_or_else(|| "unexpected Proxmox resources response".to_owned())?;

    let mut resources = Vec::with_capacity(items.len());
    for item in items {
        let Some(provider_id) = item["id"].as_str() else {
            continue;
        };
        let resource_type = item["type"].as_str().unwrap_or("qemu");
        let vmid = item["vmid"].as_u64().map(|value| value as u32);
        let node = item["node"].as_str().map(str::to_owned);
        let status = item["status"].as_str().unwrap_or("unknown");
        let state = match status {
            "running" => ResourceState::Running,
            "stopped" => ResourceState::Stopped,
            "paused" => ResourceState::Paused,
            _ => ResourceState::Unknown,
        };
        let name = item["name"]
            .as_str()
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                format!(
                    "{}-{}",
                    if resource_type == "lxc" { "lxc" } else { "vm" },
                    vmid.unwrap_or(0)
                )
            });
        let cpu_percent = item["cpu"]
            .as_f64()
            .map(|cpu| ((cpu * 100.0).clamp(0.0, 100.0)) as f32);
        let kind = if resource_type == "lxc" { "lxc" } else { "vm" };
        resources.push(VirtualResource {
            id: provider_id.replace('/', "-"),
            name,
            kind: kind.to_owned(),
            state,
            status: Some(status.to_owned()),
            cpu_percent,
            memory_used_bytes: item["mem"].as_u64(),
            memory_total_bytes: item["maxmem"].as_u64(),
            disk_used_bytes: item["disk"].as_u64(),
            disk_total_bytes: item["maxdisk"].as_u64(),
            uptime_seconds: item["uptime"].as_u64(),
            node,
            image: None,
            vmid,
            ports: Vec::new(),
        });
    }
    resources.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(VirtualizationSnapshot {
        provider: "proxmox".to_owned(),
        provider_version: version,
        info,
        resources,
    })
}

async fn collect_proxmox_info(version_value: Option<&Value>) -> Vec<VirtualizationInfoField> {
    let mut fields = Vec::new();
    if let Some(value) = version_value {
        if let Some(version) = value["version"].as_str().filter(|v| !v.is_empty()) {
            push_info(&mut fields, "Manager version", version);
        }
        if let Some(release) = value["release"].as_str().filter(|v| !v.is_empty()) {
            push_info(&mut fields, "Release", release);
        }
        if let Some(repoid) = value["repoid"].as_str().filter(|v| !v.is_empty()) {
            push_info(&mut fields, "Repository", repoid);
        }
    }
    if let Ok(status) =
        run_proxmox_command(&["get", "/cluster/status", "--output-format", "json"]).await
    {
        if let Some(items) = status.as_array() {
            let mut cluster_name = None;
            let mut nodes = Vec::new();
            for item in items {
                match item["type"].as_str() {
                    Some("cluster") => {
                        cluster_name = item["name"].as_str().map(str::to_owned);
                    }
                    Some("node") => {
                        if let Some(name) = item["name"].as_str() {
                            nodes.push(name.to_owned());
                        }
                    }
                    _ => {}
                }
            }
            if let Some(cluster) = cluster_name.filter(|name| !name.is_empty()) {
                push_info(&mut fields, "Cluster", &cluster);
            }
            if !nodes.is_empty() {
                push_info(&mut fields, "Nodes", &nodes.join(", "));
            }
        }
    }
    fields
}

static LXC_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn lxc_temp_path(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let counter = LXC_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "managez-lxc-{label}-{}-{nanos}-{counter}",
        std::process::id()
    ))
}

async fn run_lxc_script(
    vmid: u32,
    script: &str,
    args: &[&str],
) -> Result<(bool, Vec<u8>, String), String> {
    let mut command = Command::new("pct");
    command
        .arg("exec")
        .arg(vmid.to_string())
        .arg("--")
        .arg("sh")
        .arg("-c")
        .arg(script)
        .arg("sh")
        .args(args)
        .stdin(std::process::Stdio::null());
    let output = tokio::time::timeout(Duration::from_secs(30), command.output())
        .await
        .map_err(|_| "Proxmox LXC command timed out".to_owned())?
        .map_err(|err| err.to_string())?;
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Ok((output.status.success(), output.stdout, stderr))
}

async fn run_pct(args: &[String]) -> Result<(bool, String), String> {
    let mut command = Command::new("pct");
    command.args(args).stdin(std::process::Stdio::null());
    let output = tokio::time::timeout(Duration::from_secs(30), command.output())
        .await
        .map_err(|_| "Proxmox LXC command timed out".to_owned())?
        .map_err(|err| err.to_string())?;
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Ok((output.status.success(), stderr))
}

fn lxc_error(stderr: String, fallback: &str) -> String {
    if stderr.is_empty() {
        fallback.to_owned()
    } else {
        stderr
    }
}

async fn lxc_file_list(vmid: u32, path: &str) -> Result<Vec<FileEntry>, String> {
    let script = r#"cd -- "$1" 2>/dev/null || { echo 'path not found' >&2; exit 1; }
for f in * .[!.]* ..?*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  if [ -d "$f" ] && [ ! -L "$f" ]; then t=d; else t=f; fi
  s=0
  if [ -f "$f" ]; then s=$(wc -c < "$f" 2>/dev/null || echo 0); fi
  m=$(date -r "$f" +%s 2>/dev/null || echo 0)
  printf '%s\t%s\t%s\t%s\n' "$t" "$s" "$m" "$f"
done"#;
    let (ok, stdout, stderr) = run_lxc_script(vmid, script, &[path]).await?;
    if !ok {
        return Err(lxc_error(
            stderr,
            &format!("could not list LXC path: {path}"),
        ));
    }
    let output = String::from_utf8_lossy(&stdout);
    let mut entries = Vec::new();
    for line in output.lines() {
        let mut parts = line.splitn(4, '\t');
        let kind = parts.next().unwrap_or("f");
        let size = parts
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        let modified = parts
            .next()
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|value| *value > 0);
        let Some(name) = parts.next() else { continue };
        if name.is_empty() {
            continue;
        }
        entries.push(FileEntry {
            name: name.to_owned(),
            path: join_container_path(path, name),
            is_dir: kind == "d",
            size,
            modified,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

async fn lxc_file_read(vmid: u32, path: &str) -> Result<Vec<u8>, String> {
    let script = r#"if [ ! -e "$1" ] && [ ! -L "$1" ]; then echo 'file not found' >&2; exit 1; fi
if [ -d "$1" ]; then echo 'path is a directory' >&2; exit 1; fi
s=$(wc -c < "$1" 2>/dev/null || echo 0)
if [ "$s" -gt 4194304 ]; then echo 'file is too large to open in the editor (max 4 MB)' >&2; exit 1; fi"#;
    let (ok, _, stderr) = run_lxc_script(vmid, script, &[path]).await?;
    if !ok {
        return Err(lxc_error(stderr, "could not read LXC file"));
    }
    let temp = lxc_temp_path("read");
    let temp_string = temp.to_string_lossy().into_owned();
    let result = run_pct(&[
        "pull".to_owned(),
        vmid.to_string(),
        path.to_owned(),
        temp_string,
    ])
    .await;
    let (ok, stderr) = match result {
        Ok(value) => value,
        Err(err) => {
            let _ = std::fs::remove_file(&temp);
            return Err(err);
        }
    };
    if !ok {
        let _ = std::fs::remove_file(&temp);
        return Err(lxc_error(stderr, "could not read LXC file"));
    }
    let data = std::fs::read(&temp).map_err(|err| err.to_string());
    let _ = std::fs::remove_file(&temp);
    let data = data?;
    if data.len() > 4 * 1024 * 1024 {
        return Err("file is too large to open in the editor (max 4 MB)".to_owned());
    }
    Ok(data)
}

async fn lxc_file_write(vmid: u32, path: &str, data: &[u8]) -> Result<(), String> {
    if path.trim().is_empty() || path.trim() == "/" {
        return Err("invalid path".to_owned());
    }
    let temp = lxc_temp_path("write");
    std::fs::write(&temp, data).map_err(|err| err.to_string())?;
    let temp_string = temp.to_string_lossy().into_owned();
    let result = run_pct(&[
        "push".to_owned(),
        vmid.to_string(),
        temp_string,
        path.to_owned(),
    ])
    .await;
    let _ = std::fs::remove_file(&temp);
    let (ok, stderr) = result?;
    if !ok {
        return Err(lxc_error(stderr, "could not write LXC file"));
    }
    Ok(())
}

async fn lxc_file_create(vmid: u32, path: &str, directory: bool) -> Result<(), String> {
    if directory {
        let script = r#"if [ -e "$1" ] || [ -L "$1" ]; then echo 'path already exists' >&2; exit 1; fi
mkdir -p -- "$1""#;
        let (ok, _, stderr) = run_lxc_script(vmid, script, &[path]).await?;
        if !ok {
            return Err(lxc_error(stderr, "could not create directory"));
        }
        return Ok(());
    }
    let script =
        r#"if [ -e "$1" ] || [ -L "$1" ]; then echo 'path already exists' >&2; exit 1; fi"#;
    let (ok, _, stderr) = run_lxc_script(vmid, script, &[path]).await?;
    if !ok {
        return Err(lxc_error(stderr, "path already exists"));
    }
    lxc_file_write(vmid, path, b"").await
}

async fn lxc_file_delete(vmid: u32, path: &str) -> Result<(), String> {
    if path.trim().is_empty() || path.trim() == "/" {
        return Err("refusing to delete the root directory".to_owned());
    }
    let script = r#"if [ ! -e "$1" ] && [ ! -L "$1" ]; then echo 'path does not exist' >&2; exit 1; fi
rm -rf -- "$1""#;
    let (ok, _, stderr) = run_lxc_script(vmid, script, &[path]).await?;
    if !ok {
        return Err(lxc_error(stderr, "could not delete path"));
    }
    Ok(())
}

async fn lxc_file_transfer(
    vmid: u32,
    from_path: &str,
    to_path: &str,
    copy: bool,
) -> Result<(), String> {
    if copy {
        let from = join_container_path("/", from_path.trim_start_matches('/'));
        let to = join_container_path("/", to_path.trim_start_matches('/'));
        if to.starts_with(&format!("{from}/")) {
            return Err("cannot copy a path into itself".to_owned());
        }
    }
    let script = if copy {
        r#"if [ ! -e "$1" ] && [ ! -L "$1" ]; then echo 'source does not exist' >&2; exit 1; fi
cp -a -- "$1" "$2""#
    } else {
        r#"if [ ! -e "$1" ] && [ ! -L "$1" ]; then echo 'source does not exist' >&2; exit 1; fi
mv -- "$1" "$2""#
    };
    let (ok, _, stderr) = run_lxc_script(vmid, script, &[from_path, to_path]).await?;
    if !ok {
        return Err(lxc_error(stderr, "could not transfer path"));
    }
    Ok(())
}

async fn run_proxmox_command(args: &[&str]) -> Result<Value, String> {
    let output = tokio::time::timeout(
        Duration::from_secs(15),
        Command::new("pvesh").args(args).output(),
    )
    .await
    .map_err(|_| "pvesh timed out".to_owned())?
    .map_err(|err| err.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("pvesh failed: {}", stderr.trim()));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(trimmed).map_err(|err| format!("invalid pvesh JSON: {err}"))
}

async fn perform_proxmox_action(
    resource: &VirtualResource,
    action: ResourceAction,
) -> Result<(), String> {
    let (resource_type, vmid) = parse_proxmox_resource(resource)?;
    let node = resource
        .node
        .as_deref()
        .ok_or_else(|| "Proxmox resource is missing its node".to_owned())?;
    let verb = match action {
        ResourceAction::Start => "start",
        ResourceAction::Stop => "stop",
        ResourceAction::Restart => "reboot",
    };
    let path = format!("/nodes/{node}/{resource_type}/{vmid}/status/{verb}");
    let output = tokio::time::timeout(
        Duration::from_secs(60),
        Command::new("pvesh").args(["set", &path]).output(),
    )
    .await
    .map_err(|_| "pvesh timed out".to_owned())?
    .map_err(|err| err.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!("pvesh failed: {}", stderr.trim()))
    }
}

fn docker_endpoints() -> Vec<String> {
    let mut endpoints = Vec::new();
    let mut push = |value: String| {
        let value = value.trim().trim_end_matches('/').to_owned();
        if !value.is_empty() && !endpoints.contains(&value) {
            endpoints.push(value);
        }
    };
    if let Ok(host) = std::env::var("DOCKER_HOST") {
        push(host);
    }

    let mut homes: Vec<PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        homes.push(home);
    }
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        homes.push(home);
    }
    #[cfg(unix)]
    {
        // A system-mode agent runs as root, so Docker Desktop/Colima/OrbStack
        // sockets owned by the desktop users live outside root's HOME.
        for base in ["/Users", "/home"] {
            if let Ok(entries) = std::fs::read_dir(base) {
                for entry in entries.flatten() {
                    if entry.path().is_dir() {
                        homes.push(entry.path());
                    }
                }
            }
        }
    }
    for home in homes {
        for relative in [
            ".docker/run/docker.sock",
            ".docker/desktop/docker.sock",
            ".colima/default/docker.sock",
            ".colima/docker.sock",
            ".orbstack/run/docker.sock",
            ".rd/docker.sock",
        ] {
            let path = home.join(relative);
            if path.exists() {
                push(format!("unix://{}", path.display()));
            }
        }
    }
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        let path = PathBuf::from(runtime).join("docker.sock");
        if path.exists() {
            push(format!("unix://{}", path.display()));
        }
    }
    push("unix:///var/run/docker.sock".to_owned());
    push("unix:///run/docker.sock".to_owned());
    endpoints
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
