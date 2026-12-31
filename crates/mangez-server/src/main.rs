mod agent_hub;
mod auth;
mod authz;
mod config;
mod config_auth;
mod error;
mod mail;
mod routes;
mod security;
mod session;
mod settings;
mod state;

use std::sync::Arc;

use clap::{Parser, Subcommand};
use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

use crate::config::Config;
use crate::state::AppState;

#[derive(Parser)]
#[command(name = "mangez-server", version = mangez_core::BUILD_VERSION)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Generate a one-time config access code (valid for 5 minutes of inactivity).
    ConfigOtp,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenvy::dotenv();
    if std::env::var_os("DATABASE_URL").is_none() {
        let env_path = std::env::var_os("MANGEZ_SERVER_ENV")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("/etc/mangez/server.env"));
        let _ = dotenvy::from_path(&env_path);
    }
    let cli = Cli::parse();

    let config = Config::from_env().map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("config error: {e}"),
        )
    })?;

    if let Some(Command::ConfigOtp) = cli.command {
        return config_otp(&config).await;
    }

    init_tracing();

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

async fn config_otp(config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
    let db = mangez_db::connect_and_migrate(&config.database_url).await?;
    let now = chrono::Utc::now();
    mangez_db::config_otp::Entity::delete_many()
        .filter(mangez_db::config_otp::Column::ExpiresAt.lte(now.fixed_offset()))
        .exec(&db)
        .await?;
    let token = mangez_auth::generate_opaque_token();
    let row = mangez_db::config_otp::ActiveModel {
        id: sea_orm::ActiveValue::Set(mangez_core::next_id()),
        token_hash: sea_orm::ActiveValue::Set(mangez_auth::hash_opaque_token(&token)),
        created_at: sea_orm::ActiveValue::Set(now.fixed_offset()),
        expires_at: sea_orm::ActiveValue::Set(
            (now + chrono::Duration::seconds(config_auth::CONFIG_OTP_TTL_SECS)).fixed_offset(),
        ),
    };
    sea_orm::ActiveModelTrait::insert(row, &db).await?;
    let base = config
        .public_url
        .clone()
        .or_else(|| config.allowed_origins.first().cloned())
        .unwrap_or_else(|| "http://localhost:5173".to_owned());
    println!(
        "Config access code (valid for 5 minutes without activity):\n\n    {token}\n\nOpen {}/config and enter the code.",
        base.trim_end_matches('/')
    );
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
