use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use mangez_core::DEFAULT_HEARTBEAT_INTERVAL_SECS;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

fn default_heartbeat_interval() -> u64 {
    DEFAULT_HEARTBEAT_INTERVAL_SECS
}

fn default_vnc_target() -> String {
    "127.0.0.1:5900".to_owned()
}

fn default_vnc_auto() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    pub server_url: String,
    pub agent_id: Uuid,
    pub agent_token: String,
    #[serde(default = "default_heartbeat_interval")]
    pub heartbeat_interval_seconds: u64,
    /// Local VNC server address on this machine used for browser VNC sessions.
    #[serde(default = "default_vnc_target")]
    pub vnc_target: String,
    /// Automatically start or provision a local VNC server when a session opens.
    #[serde(default = "default_vnc_auto")]
    pub vnc_auto: bool,
    /// Optional password to use when the agent starts a local VNC server.
    #[serde(default)]
    pub vnc_password: Option<String>,
}

impl AgentConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read agent config {}", path.display()))?;
        serde_json::from_str(&raw)
            .with_context(|| format!("invalid agent config {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("failed to create {}", parent.display()))?;
            }
        }
        let data = serde_json::to_vec_pretty(self)?;

        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;

            let mut file = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(path)
                .with_context(|| format!("failed to write agent config {}", path.display()))?;
            file.write_all(&data)?;
        }
        #[cfg(not(unix))]
        {
            fs::write(path, &data)
                .with_context(|| format!("failed to write agent config {}", path.display()))?;
        }

        Ok(())
    }
}
