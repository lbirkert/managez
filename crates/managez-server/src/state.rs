use std::sync::Arc;

use sea_orm::DatabaseConnection;

use webauthn_rs::prelude::Webauthn;

use crate::agent_hub::{AgentHub, DockerHub, FileHub, TerminalHub, VncHub};
use crate::config::Config;

#[derive(Clone)]
pub struct AppState {
    pub db: DatabaseConnection,
    pub config: Arc<Config>,
    pub webauthn: Arc<Webauthn>,
    pub agent_hub: AgentHub,
    pub docker_hub: DockerHub,
    pub file_hub: FileHub,
    pub terminal_hub: TerminalHub,
    pub vnc_hub: VncHub,
}
