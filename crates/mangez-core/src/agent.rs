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
    /// One-time enrollment token generated from the UI/API.
    pub token: String,
    /// Optional display name; falls back to the token name, then hostname.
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

/// Resources discovered on a host running Docker or Proxmox VE.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VirtualizationSnapshot {
    pub provider: String,
    #[serde(default)]
    pub provider_version: Option<String>,
    #[serde(default)]
    pub resources: Vec<VirtualResource>,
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
    }
}
