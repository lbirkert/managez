mod agent_hub;
mod auth;
mod authz;
mod config;
mod error;
mod routes;
mod security;
mod session;
mod state;

use std::sync::Arc;

use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

use crate::config::Config;
use crate::state::AppState;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenvy::dotenv();
    init_tracing();

    let config = Config::from_env().map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("config error: {e}"),
        )
    })?;

    tracing::info!("connecting to database");
    let db = mangez_db::connect_and_migrate(&config.database_url).await?;

    let webauthn = security::build_webauthn(&config).map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("webauthn config error: {e}"),
        )
    })?;

    let bind_addr = config.bind_addr.clone();
    let state = AppState {
        db,
        config: Arc::new(config),
        webauthn: Arc::new(webauthn),
        agent_hub: agent_hub::AgentHub::default(),
        docker_hub: agent_hub::DockerHub::default(),
        terminal_hub: agent_hub::TerminalHub::default(),
        vnc_hub: agent_hub::VncHub::default(),
    };
    let app = routes::build_router(state);

    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    tracing::info!(%bind_addr, "mangez api listening");
    axum::serve(listener, app).await?;

    Ok(())
}

fn init_tracing() {
    tracing_subscriber::registry()
        .with(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,mangez_server=debug,tower_http=info")),
        )
        .with(fmt::layer())
        .init();
}
