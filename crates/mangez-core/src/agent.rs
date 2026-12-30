//! Wire protocol shared by `mangez-agent` and the server.
//!
//! The agent is always the one opening the outbound WebSocket connection, so
//! standalone hosts do not need inbound firewall rules or a public SSH port.

use serde::{Deserialize, Serialize};

use crate::id::Snowflake;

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
