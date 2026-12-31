//! Local virtualization host detection and resource management.
//!
//! The agent looks for a Proxmox VE installation or a Docker daemon on the
//! machine it runs on and reports discovered containers/VMs back to the
//! server. This keeps virtualization hosts behind the same outbound,
//! agent-first connection as standalone machines.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::terminal::TerminalCommand;
use futures_util::StreamExt;
use mangez_core::{
    DockerImage, ResourceAction, ResourceState, VirtualResource, VirtualizationInfoField,
    VirtualizationSnapshot,
};
use serde_json::Value;
use tokio::process::Command;
use tokio::sync::{Mutex, RwLock};

#[derive(Clone)]
pub struct VirtualizationManager {
    provider: Arc<Mutex<Option<DetectedProvider>>>,
    resources: Arc<RwLock<HashMap<String, VirtualResource>>>,
    last_snapshot: Arc<RwLock<Option<VirtualizationSnapshot>>>,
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
struct DockerClient {
    http: reqwest::Client,
    base: String,
    endpoint: String,
}

impl VirtualizationManager {
    pub fn new() -> Self {
        Self {
            provider: Arc::new(Mutex::new(None)),
            resources: Arc::new(RwLock::new(HashMap::new())),
            last_snapshot: Arc::new(RwLock::new(None)),
            detect_lock: Arc::new(Mutex::new(())),
        }
    }

    async fn ensure_provider(&self) -> Option<DetectedProvider> {
        if let Some(provider) = self.provider.lock().await.clone() {
            return Some(provider);
        }
        let _detect_guard = self.detect_lock.lock().await;
        if let Some(provider) = self.provider.lock().await.clone() {
            return Some(provider);
        }
        let detected = detect_provider().await;
        if let Some(provider) = &detected {
            tracing::info!(provider = %provider_name(provider), "detected virtualization host");
        }
        *self.provider.lock().await = detected.clone();
        detected
    }

    async fn store_snapshot(&self, snapshot: &VirtualizationSnapshot) {
        let resources = snapshot
            .resources
            .iter()
            .cloned()
            .map(|resource| (resource.id.clone(), resource))
            .collect();
        *self.resources.write().await = resources;
        *self.last_snapshot.write().await = Some(snapshot.clone());
    }

    async fn cached_resource(
        &self,
        resource_id: &str,
        provider: &DetectedProvider,
    ) -> Result<VirtualResource, String> {
        if let Some(resource) = self.resources.read().await.get(resource_id).cloned() {
            return Ok(resource);
        }
        let snapshot = collect_snapshot(provider).await?;
        self.store_snapshot(&snapshot).await;
        self.resources
            .read()
            .await
            .get(resource_id)
            .cloned()
            .ok_or_else(|| format!("resource not found: {resource_id}"))
    }

    pub async fn collect(&self) -> Option<VirtualizationSnapshot> {
        let provider = self.ensure_provider().await?;
        match collect_snapshot(&provider).await {
            Ok(snapshot) => {
                self.store_snapshot(&snapshot).await;
                tracing::debug!(
                    provider = %snapshot.provider,
                    resources = snapshot.resources.len(),
                    "collected virtualization resources"
                );
                Some(snapshot)
            }
            Err(err) => {
                tracing::warn!(error = %err, "failed to collect virtualization resources");
                Some(VirtualizationSnapshot {
                    provider: provider_name(&provider).to_owned(),
                    provider_version: None,
                    info: Vec::new(),
                    resources: Vec::new(),
                })
            }
        }
    }

    pub async fn shell_command(&self, resource_id: &str) -> Result<TerminalCommand, String> {
        let provider = self
            .ensure_provider()
            .await
            .ok_or_else(|| "no supported virtualization provider detected".to_owned())?;
        let resource = self.cached_resource(resource_id, &provider).await?;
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

    /// Opens a Proxmox VNC proxy for a QEMU VM and returns its local address
    /// (with the password the proxy expects).
    pub async fn vnc_endpoint(&self, resource_id: &str) -> Result<VncProxyEndpoint, String> {
        let provider = self
            .ensure_provider()
            .await
            .ok_or_else(|| "no supported virtualization provider detected".to_owned())?;
        let resource = self.cached_resource(resource_id, &provider).await?;
        match provider {
            DetectedProvider::Proxmox => {
                if resource.kind != "vm" {
                    return Err("VNC is only available for Proxmox VMs".to_owned());
                }
                let (resource_type, vmid) = parse_proxmox_resource(&resource)?;
                if resource_type != "qemu" {
                    return Err("VNC is only available for Proxmox QEMU VMs".to_owned());
                }
                let node = resource
                    .node
                    .as_deref()
                    .ok_or_else(|| "Proxmox resource is missing its node".to_owned())?;
                let path = format!("/nodes/{node}/qemu/{vmid}/vncproxy");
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
            DetectedProvider::Docker(_) => Err("VNC is only available for Proxmox VMs".to_owned()),
        }
    }

    pub async fn list_docker_images(&self) -> Result<Vec<DockerImage>, String> {
        let provider = self
            .ensure_provider()
            .await
            .ok_or_else(|| "no supported virtualization provider detected".to_owned())?;
        match provider {
            DetectedProvider::Docker(client) => client.list_images().await,
            DetectedProvider::Proxmox => {
                Err("image listing is only available on Docker hosts".to_owned())
            }
        }
    }

    pub async fn create_docker_container(
        &self,
        image: &str,
        name: Option<&str>,
    ) -> Result<(String, Option<VirtualizationSnapshot>), String> {
        let provider = self
            .ensure_provider()
            .await
            .ok_or_else(|| "no supported virtualization provider detected".to_owned())?;
        let container_id = match &provider {
            DetectedProvider::Docker(client) => client.create_container(image, name).await?,
            DetectedProvider::Proxmox => {
                return Err("containers can only be created on Docker hosts".to_owned());
            }
        };
        tokio::time::sleep(Duration::from_millis(600)).await;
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

    pub async fn remove_docker_container(
        &self,
        resource_id: &str,
        force: bool,
    ) -> Result<Option<VirtualizationSnapshot>, String> {
        let provider = self
            .ensure_provider()
            .await
            .ok_or_else(|| "no supported virtualization provider detected".to_owned())?;
        if !matches!(&provider, DetectedProvider::Docker(_)) {
            return Err("containers can only be removed on Docker hosts".to_owned());
        }
        let resource = self.cached_resource(resource_id, &provider).await?;
        if resource.kind != "container" {
            return Err("only Docker containers can be removed".to_owned());
        }
        let DetectedProvider::Docker(client) = &provider else {
            unreachable!();
        };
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

    /// Stops all running child containers/VMs before the host is powered off
    /// or rebooted. Returns `(stopped, failed, refreshed_snapshot)`.
    ///
    /// Failures are logged and reported, but never block the host power
    /// action itself: the operating system/provider will stop any remaining
    /// workloads during shutdown anyway.
    pub async fn stop_children_for_host_power(
        &self,
    ) -> (usize, usize, Option<VirtualizationSnapshot>) {
        let Some(provider) = self.ensure_provider().await else {
            return (0, 0, None);
        };
        let snapshot = match self.last_snapshot.read().await.clone() {
            Some(snapshot) => snapshot,
            None => match collect_snapshot(&provider).await {
                Ok(snapshot) => {
                    self.store_snapshot(&snapshot).await;
                    snapshot
                }
                Err(err) => {
                    tracing::warn!(error = %err, "failed to collect virtualization resources before host power action");
                    let resources = self.resources.read().await.values().cloned().collect();
                    VirtualizationSnapshot {
                        provider: provider_name(&provider).to_owned(),
                        provider_version: None,
                        info: Vec::new(),
                        resources,
                    }
                }
            },
        };

        let targets: Vec<VirtualResource> = snapshot
            .resources
            .iter()
            .filter(|resource| {
                matches!(
                    resource.state,
                    ResourceState::Running | ResourceState::Paused
                )
            })
            .cloned()
            .collect();
        if targets.is_empty() {
            return (0, 0, Some(snapshot));
        }

        let results: Vec<(VirtualResource, Result<(), String>)> =
            futures_util::stream::iter(targets)
                .map(|resource| {
                    let provider = provider.clone();
                    async move {
                        let result = tokio::time::timeout(
                            Duration::from_secs(35),
                            perform_provider_action(&provider, &resource, ResourceAction::Stop),
                        )
                        .await
                        .map_err(|_| "stop timed out".to_owned())
                        .and_then(|result| result);
                        (resource, result)
                    }
                })
                .buffer_unordered(6)
                .collect()
                .await;

        let mut stopped: usize = 0;
        let mut failed: usize = 0;
        let mut resources = snapshot.resources;
        for (target, result) in results {
            match result {
                Ok(()) => {
                    stopped += 1;
                    tracing::info!(resource = %target.name, "stopped child machine before host power action");
                    if let Some(resource) = resources.iter_mut().find(|item| item.id == target.id) {
                        resource.state = ResourceState::Stopped;
                        resource.status = Some("stopped".to_owned());
                    }
                }
                Err(err) => {
                    failed += 1;
                    tracing::warn!(resource = %target.name, error = %err, "failed to stop child machine before host power action");
                }
            }
        }

        let updated = VirtualizationSnapshot {
            provider: snapshot.provider,
            provider_version: snapshot.provider_version,
            info: snapshot.info,
            resources,
        };
        self.store_snapshot(&updated).await;
        (stopped, failed, Some(updated))
    }

    pub async fn perform_action(
        &self,
        resource_id: &str,
        action: ResourceAction,
    ) -> Result<Option<VirtualizationSnapshot>, String> {
        let provider = self
            .ensure_provider()
            .await
            .ok_or_else(|| "no supported virtualization provider detected".to_owned())?;
        let resource = self.cached_resource(resource_id, &provider).await?;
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

async fn detect_provider() -> Option<DetectedProvider> {
    if proxmox_available().await {
        return Some(DetectedProvider::Proxmox);
    }
    if let Some(client) = DockerClient::connect().await {
        return Some(DetectedProvider::Docker(client));
    }
    None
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

    async fn create_container(&self, image: &str, name: Option<&str>) -> Result<String, String> {
        let mut response = self.create_container_request(image, name).await?;
        if response.status().as_u16() == 404 {
            self.pull_image(image).await?;
            response = self.create_container_request(image, name).await?;
        }
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(format!(
                "Docker could not create container: {status}: {body}"
            ));
        }
        let created: Value = response
            .json()
            .await
            .map_err(|err| format!("invalid Docker create response: {err}"))?;
        let container_id = created["Id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| "Docker did not return a container id".to_owned())?
            .to_owned();

        let start = self
            .http
            .post(self.url(&format!("/containers/{container_id}/start")))
            .timeout(Duration::from_secs(45))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if !start.status().is_success() {
            let status = start.status();
            let body = start.text().await.unwrap_or_default();
            return Err(format!(
                "Docker could not start container: {status}: {body}"
            ));
        }
        Ok(container_id)
    }

    async fn create_container_request(
        &self,
        image: &str,
        name: Option<&str>,
    ) -> Result<reqwest::Response, String> {
        let mut request = self
            .http
            .post(self.url("/containers/create"))
            .timeout(Duration::from_secs(30))
            .json(&serde_json::json!({
                "Image": image,
                "Tty": true,
                "OpenStdin": true,
            }));
        if let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) {
            request = request.query(&[("name", name)]);
        }
        request.send().await.map_err(|err| err.to_string())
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

fn apply_docker_inspect(resource: &mut VirtualResource, inspect: &Value) {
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
