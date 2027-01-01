//! Wire protocol shared by `managez-agent` and the server.
//!
//! The agent is always the one opening the outbound WebSocket connection, so
//! standalone hosts do not need inbound firewall rules or a public SSH port.

use serde::{Deserialize, Serialize};

use crate::id::Snowflake;
use crate::provider::{ResourceAction, ResourceState};

pub const AGENT_PROTOCOL_VERSION: u32 = 1;
pub const DEFAULT_HEARTBEAT_INTERVAL_SECS: u64 = 15;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrollmentRequest {
    /// Long-lived API key assigned to the machine.
    #[serde(alias = "token")]
    pub api_key: String,
    /// Accepted for backward compatibility; machine names are managed by the dashboard.
    #[serde(default)]
    pub name: Option<String>,
    pub hostname: String,
    pub os: String,
    pub arch: String,
    #[serde(default)]
    pub agent_version: Option<String>,
    /// Transient agents are removed from the dashboard when they disconnect.
    #[serde(default)]
    pub transient: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrollmentResponse {
    pub agent_id: Snowflake,
    /// Long-lived credential for the agent; only returned at enrollment.
    pub agent_token: String,
    pub heartbeat_interval_seconds: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentAction {
    Shutdown,
    Reboot,
}

impl AgentAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shutdown => "shutdown",
            Self::Reboot => "reboot",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "shutdown" => Some(Self::Shutdown),
            "reboot" => Some(Self::Reboot),
            _ => None,
        }
    }
}

/// A port published by a Docker container on its host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourcePort {
    #[serde(default)]
    pub host_ip: Option<String>,
    pub host_port: u16,
    pub container_port: u16,
    #[serde(default = "default_tcp_protocol")]
    pub protocol: String,
}

fn default_tcp_protocol() -> String {
    "tcp".to_owned()
}

/// A child resource discovered by a virtualization host (container, VM, ...).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VirtualResource {
    /// Provider-local identifier, e.g. a Docker container id or `qemu-100`.
    pub id: String,
    pub name: String,
    /// `container`, `vm` or `lxc`.
    pub kind: String,
    pub state: ResourceState,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub cpu_percent: Option<f32>,
    #[serde(default)]
    pub memory_used_bytes: Option<u64>,
    #[serde(default)]
    pub memory_total_bytes: Option<u64>,
    #[serde(default)]
    pub disk_used_bytes: Option<u64>,
    #[serde(default)]
    pub disk_total_bytes: Option<u64>,
    #[serde(default)]
    pub uptime_seconds: Option<u64>,
    #[serde(default)]
    pub node: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub vmid: Option<u32>,
    /// Host port bindings published by a Docker container.
    #[serde(default)]
    pub ports: Vec<ResourcePort>,
}

/// A Docker image available on a virtualization host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DockerImage {
    pub id: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub size_bytes: u64,
}

/// Configuration used to create or update a Docker container.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DockerContainerConfig {
    pub image: String,
    #[serde(default)]
    pub name: Option<String>,
    /// Bind mounts, each in Dockers `source:target[:ro]` format.
    #[serde(default)]
    pub binds: Vec<String>,
    /// Port mappings, each in `host:container[/tcp|udp]` format.
    #[serde(default)]
    pub ports: Vec<String>,
    /// Environment variables, each in `KEY=VALUE` format.
    #[serde(default)]
    pub env: Vec<String>,
    /// Optional command arguments, one per entry.
    #[serde(default)]
    pub command: Vec<String>,
}

/// One entry in a directory listing returned by the agent file manager.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    #[serde(default)]
    pub modified: Option<i64>,
}

/// A labelled provider detail shown in the machine inspection view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VirtualizationInfoField {
    pub label: String,
    pub value: String,
}

/// Resources discovered on a host running Docker or Proxmox VE.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VirtualizationSnapshot {
    pub provider: String,
    #[serde(default)]
    pub provider_version: Option<String>,
    #[serde(default)]
    pub info: Vec<VirtualizationInfoField>,
    #[serde(default)]
    pub resources: Vec<VirtualResource>,
}

/// Metadata for a virtualization provider detected on a machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VirtualizationProvider {
    pub provider: String,
    #[serde(default)]
    pub provider_version: Option<String>,
    #[serde(default)]
    pub info: Vec<VirtualizationInfoField>,
}

impl From<&VirtualizationSnapshot> for VirtualizationProvider {
    fn from(snapshot: &VirtualizationSnapshot) -> Self {
        Self {
            provider: snapshot.provider.clone(),
            provider_version: snapshot.provider_version.clone(),
            info: snapshot.info.clone(),
        }
    }
}

/// A physical storage device or mounted volume reported by the agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StorageDevice {
    pub name: String,
    #[serde(default)]
    pub model: Option<String>,
    /// e.g. `ssd`, `hdd`, `nvme`, `volume`.
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
    #[serde(default)]
    pub mount_point: Option<String>,
    #[serde(default)]
    pub file_system: Option<String>,
}

/// A network interface reported by the agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetworkDevice {
    pub name: String,
    #[serde(default)]
    pub mac_address: Option<String>,
    #[serde(default)]
    pub addresses: Vec<String>,
    #[serde(default)]
    pub mtu: Option<u64>,
}

/// A network service listening on the host or published by Docker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetworkService {
    pub name: String,
    /// `host` or `docker`.
    #[serde(default)]
    pub source: String,
    pub protocol: String,
    pub address: String,
    pub port: u16,
    /// Target port inside a Docker container, e.g. `80/tcp`.
    #[serde(default)]
    pub target: Option<String>,
}

/// Static hardware and operating-system information collected by the agent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HostInfo {
    #[serde(default)]
    pub os_name: Option<String>,
    #[serde(default)]
    pub os_version: Option<String>,
    #[serde(default)]
    pub kernel_version: Option<String>,
    #[serde(default)]
    pub machine_model: Option<String>,
    #[serde(default)]
    pub cpu_model: Option<String>,
    #[serde(default)]
    pub cpu_physical_cores: Option<u32>,
    #[serde(default)]
    pub cpu_logical_cores: Option<u32>,
    #[serde(default)]
    pub memory_type: Option<String>,
    #[serde(default)]
    pub memory_speed_mhz: Option<u32>,
    #[serde(default)]
    pub memory_total_bytes: Option<u64>,
    #[serde(default)]
    pub storage_devices: Vec<StorageDevice>,
    #[serde(default)]
    pub network_devices: Vec<NetworkDevice>,
    #[serde(default)]
    pub network_services: Vec<NetworkService>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentMetrics {
    pub cpu_percent: f32,
    pub memory_used_bytes: u64,
    pub memory_total_bytes: u64,
    pub disk_used_bytes: u64,
    pub disk_total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentToServer {
    Heartbeat {
        protocol_version: u32,
        /// Version string of the running agent binary.
        #[serde(default)]
        agent_version: String,
        uptime_seconds: u64,
        metrics: AgentMetrics,
        /// Legacy single snapshot of the local virtualization provider, if any.
        #[serde(default)]
        virtualization: Option<VirtualizationSnapshot>,
        /// Snapshots of all detected virtualization providers (Docker/Proxmox VE).
        #[serde(default)]
        virtualizations: Vec<VirtualizationSnapshot>,
        /// Static machine/OS/hardware information, if known.
        #[serde(default)]
        host_info: Option<HostInfo>,
    },
    /// Base64-encoded bytes produced by an interactive terminal session.
    TerminalOutput { session_id: Snowflake, data: String },
    TerminalClosed {
        session_id: Snowflake,
        reason: Option<String>,
    },
    /// Base64-encoded RFB bytes read from the local VNC target.
    VncOutput { session_id: Snowflake, data: String },
    VncClosed {
        session_id: Snowflake,
        reason: Option<String>,
    },
    /// Result of a host power action requested by the server.
    ActionResult {
        action: AgentAction,
        success: bool,
        message: String,
    },
    /// Result of a virtualization resource action; includes a refreshed snapshot.
    VirtualizationActionResult {
        action_id: Snowflake,
        resource_id: String,
        action: ResourceAction,
        success: bool,
        message: String,
        #[serde(default)]
        snapshot: Option<VirtualizationSnapshot>,
        /// All refreshed provider snapshots when available.
        #[serde(default)]
        snapshots: Vec<VirtualizationSnapshot>,
    },
    /// Images available on a Docker host.
    DockerImages {
        request_id: Snowflake,
        success: bool,
        message: String,
        #[serde(default)]
        images: Vec<DockerImage>,
    },
    /// Result of creating, starting, or removing a Docker container.
    DockerOperation {
        request_id: Snowflake,
        success: bool,
        message: String,
        #[serde(default)]
        resource_id: Option<String>,
        #[serde(default)]
        snapshot: Option<VirtualizationSnapshot>,
        /// All refreshed provider snapshots when available.
        #[serde(default)]
        snapshots: Vec<VirtualizationSnapshot>,
    },
    /// Log output read from a Docker container.
    DockerLogs {
        request_id: Snowflake,
        success: bool,
        message: String,
        #[serde(default)]
        logs: String,
    },
    /// Inspected configuration of a Docker container.
    DockerInspect {
        request_id: Snowflake,
        success: bool,
        message: String,
        #[serde(default)]
        config: Option<DockerContainerConfig>,
    },
    /// Result of listing or reading files on a host or container.
    FileResponse {
        request_id: Snowflake,
        success: bool,
        message: String,
        #[serde(default)]
        entries: Vec<FileEntry>,
        /// Base64-encoded file content when reading a file.
        #[serde(default)]
        content: Option<String>,
    },
    /// Progress report while the agent downloads/builds an update.
    UpdateStatus {
        target_version: String,
        state: String,
        #[serde(default)]
        message: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerToAgent {
    Connected {
        protocol_version: u32,
        heartbeat_interval_seconds: u64,
        server_version: String,
    },
    HeartbeatAck,
    TerminalOpen {
        session_id: Snowflake,
        cols: u16,
        rows: u16,
        /// When set, open a console inside a virtualization resource instead of the host.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resource_id: Option<String>,
    },
    /// Raw UTF-8 terminal input to write to the PTY.
    TerminalInput {
        session_id: Snowflake,
        data: String,
    },
    TerminalResize {
        session_id: Snowflake,
        cols: u16,
        rows: u16,
    },
    TerminalClose {
        session_id: Snowflake,
    },
    VncOpen {
        session_id: Snowflake,
        /// When set, open a console inside a virtualization resource instead of the host.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resource_id: Option<String>,
    },
    /// Base64-encoded RFB bytes from the browser to write to the VNC socket.
    VncInput {
        session_id: Snowflake,
        data: String,
    },
    VncClose {
        session_id: Snowflake,
    },
    /// Ask the agent to shut down or reboot its host.
    Action {
        action: AgentAction,
    },
    /// Ask the agent to start, stop or restart a local container/VM.
    VirtualizationAction {
        action_id: Snowflake,
        resource_id: String,
        action: ResourceAction,
    },
    /// Ask a Docker host to list its local images.
    DockerListImages {
        request_id: Snowflake,
    },
    /// Ask a Docker host to create a container from an image.
    DockerCreateContainer {
        request_id: Snowflake,
        image: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        binds: Vec<String>,
        #[serde(default)]
        ports: Vec<String>,
        #[serde(default)]
        env: Vec<String>,
        #[serde(default)]
        command: Vec<String>,
    },
    /// Ask a Docker host to inspect a container's configuration.
    DockerInspectContainer {
        request_id: Snowflake,
        resource_id: String,
    },
    /// Ask a Docker host to recreate a container with updated configuration.
    DockerUpdateContainer {
        request_id: Snowflake,
        resource_id: String,
        config: DockerContainerConfig,
    },
    /// Ask a Docker host to remove a container.
    DockerRemoveContainer {
        request_id: Snowflake,
        resource_id: String,
        #[serde(default)]
        force: bool,
    },
    /// Ask a Docker host to return recent log lines for a container.
    DockerGetLogs {
        request_id: Snowflake,
        resource_id: String,
        #[serde(default)]
        tail: u32,
    },
    /// List files in a host or container directory (host when `resource_id` is absent).
    FileList {
        request_id: Snowflake,
        #[serde(default)]
        resource_id: Option<String>,
        path: String,
    },
    /// Read a text/binary file from a host or container.
    FileRead {
        request_id: Snowflake,
        #[serde(default)]
        resource_id: Option<String>,
        path: String,
    },
    /// Overwrite/create a file (base64-encoded content).
    FileWrite {
        request_id: Snowflake,
        #[serde(default)]
        resource_id: Option<String>,
        path: String,
        content: String,
    },
    /// Create a file or directory.
    FileCreate {
        request_id: Snowflake,
        #[serde(default)]
        resource_id: Option<String>,
        path: String,
        #[serde(default)]
        directory: bool,
    },
    /// Delete a file or directory recursively.
    FileDelete {
        request_id: Snowflake,
        #[serde(default)]
        resource_id: Option<String>,
        path: String,
    },
    /// Copy or move a file/directory.
    FileTransfer {
        request_id: Snowflake,
        #[serde(default)]
        resource_id: Option<String>,
        from_path: String,
        to_path: String,
        #[serde(default)]
        copy: bool,
    },
    /// Ask the agent to download/build and switch to a fresh build.
    UpdateAgent {
        version: String,
    },
    Error {
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_roundtrip_as_tagged_json() {
        let heartbeat = AgentToServer::Heartbeat {
            protocol_version: AGENT_PROTOCOL_VERSION,
            agent_version: "0.1.0+test".to_owned(),
            uptime_seconds: 123,
            metrics: AgentMetrics {
                cpu_percent: 12.5,
                memory_used_bytes: 1024,
                memory_total_bytes: 4096,
                disk_used_bytes: 10,
                disk_total_bytes: 20,
            },
            virtualization: Some(VirtualizationSnapshot {
                provider: "docker".to_owned(),
                provider_version: Some("27.0.0".to_owned()),
                info: vec![VirtualizationInfoField {
                    label: "Endpoint".to_owned(),
                    value: "unix:///var/run/docker.sock".to_owned(),
                }],
                resources: vec![VirtualResource {
                    id: "abc123".to_owned(),
                    name: "web".to_owned(),
                    kind: "container".to_owned(),
                    state: ResourceState::Running,
                    status: Some("Up 2 hours".to_owned()),
                    cpu_percent: Some(1.5),
                    memory_used_bytes: Some(1024),
                    memory_total_bytes: Some(4096),
                    disk_used_bytes: None,
                    disk_total_bytes: None,
                    uptime_seconds: Some(7200),
                    node: None,
                    image: Some("nginx:latest".to_owned()),
                    vmid: None,
                    ports: vec![ResourcePort {
                        host_ip: Some("127.0.0.1".to_owned()),
                        host_port: 8080,
                        container_port: 80,
                        protocol: "tcp".to_owned(),
                    }],
                }],
            }),
            virtualizations: vec![VirtualizationSnapshot {
                provider: "docker".to_owned(),
                provider_version: Some("27.0.0".to_owned()),
                info: vec![VirtualizationInfoField {
                    label: "Endpoint".to_owned(),
                    value: "unix:///var/run/docker.sock".to_owned(),
                }],
                resources: vec![],
            }],
            host_info: Some(HostInfo {
                os_name: Some("Linux".to_owned()),
                os_version: Some("24.04".to_owned()),
                kernel_version: Some("6.8.0".to_owned()),
                machine_model: Some("ThinkPad".to_owned()),
                cpu_model: Some("AMD Ryzen 7".to_owned()),
                cpu_physical_cores: Some(8),
                cpu_logical_cores: Some(16),
                memory_type: Some("DDR5".to_owned()),
                memory_speed_mhz: Some(5600),
                memory_total_bytes: Some(4096),
                storage_devices: vec![StorageDevice {
                    name: "nvme0n1".to_owned(),
                    model: Some("Samsung 990 PRO".to_owned()),
                    kind: Some("nvme".to_owned()),
                    size_bytes: Some(1024),
                    mount_point: Some("/".to_owned()),
                    file_system: Some("ext4".to_owned()),
                }],
                network_devices: vec![NetworkDevice {
                    name: "eth0".to_owned(),
                    mac_address: Some("aa:bb:cc:dd:ee:ff".to_owned()),
                    addresses: vec!["192.168.1.10/24".to_owned()],
                    mtu: Some(1500),
                }],
                network_services: vec![NetworkService {
                    name: "nginx".to_owned(),
                    source: "host".to_owned(),
                    protocol: "tcp".to_owned(),
                    address: "0.0.0.0".to_owned(),
                    port: 443,
                    target: None,
                }],
            }),
        };
        let json = serde_json::to_value(&heartbeat).unwrap();
        assert_eq!(json["type"], "heartbeat");
        let parsed: AgentToServer = serde_json::from_value(json).unwrap();
        assert_eq!(parsed, heartbeat);

        let connected = ServerToAgent::Connected {
            protocol_version: AGENT_PROTOCOL_VERSION,
            heartbeat_interval_seconds: DEFAULT_HEARTBEAT_INTERVAL_SECS,
            server_version: "0.1.0".to_owned(),
        };
        let json = serde_json::to_string(&connected).unwrap();
        assert!(json.contains("\"type\":\"connected\""));
        let parsed: ServerToAgent = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, connected);

        let update = ServerToAgent::UpdateAgent {
            version: "0.2.0".to_owned(),
        };
        let json = serde_json::to_string(&update).unwrap();
        assert!(json.contains("\"type\":\"update_agent\""));
        let parsed: ServerToAgent = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, update);
    }
}
