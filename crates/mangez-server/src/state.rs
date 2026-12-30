use std::sync::Arc;

use sea_orm::DatabaseConnection;

use crate::agent_hub::{AgentHub, TerminalHub, VncHub};
use crate::config::Config;

#[derive(Clone)]
pub struct AppState {
    pub db: DatabaseConnection,
    pub config: Arc<Config>,
    pub agent_hub: AgentHub,
    pub terminal_hub: TerminalHub,
    pub vnc_hub: VncHub,
}
