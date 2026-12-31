//! Wire protocol shared by `mangez-agent` and the server.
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
        uptime_seconds: u64,
        metrics: AgentMetrics,
        /// Snapshot of the local virtualization provider (Docker/Proxmox VE), if any.
        #[serde(default)]
        virtualization: Option<VirtualizationSnapshot>,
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
    },
    /// Refreshed virtualization snapshot sent outside the heartbeat loop (for
    /// example after child workloads were stopped before a host power action).
    VirtualizationUpdate { snapshot: VirtualizationSnapshot },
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
    /// Ask a Docker host to create and start a container from an image.
    DockerCreateContainer {
        request_id: Snowflake,
        image: String,
        #[serde(default)]
        name: Option<String>,
    },
    /// Ask a Docker host to remove a container.
    DockerRemoveContainer {
        request_id: Snowflake,
        resource_id: String,
        #[serde(default)]
        force: bool,
    },
    /// Ask the agent to exit so its launcher/service can fetch a fresh build.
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
                }],
            }),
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

        let snapshot_update = AgentToServer::VirtualizationUpdate {
            snapshot: VirtualizationSnapshot {
                provider: "docker".to_owned(),
                provider_version: None,
                info: Vec::new(),
                resources: Vec::new(),
            },
        };
        let json = serde_json::to_string(&snapshot_update).unwrap();
        assert!(json.contains("\"type\":\"virtualization_update\""));
        let parsed: AgentToServer = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, snapshot_update);
    }
}
