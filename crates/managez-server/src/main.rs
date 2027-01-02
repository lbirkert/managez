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
#[command(name = "managez-server", version = managez_core::BUILD_VERSION)]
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
        let env_path = std::env::var_os("MANAGEZ_SERVER_ENV")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("/etc/managez/server.env"));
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
    let db = managez_db::connect_and_migrate(&config.database_url).await?;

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
        file_hub: agent_hub::FileHub::default(),
        terminal_hub: agent_hub::TerminalHub::default(),
        vnc_hub: agent_hub::VncHub::default(),
    };
    let app = routes::build_router(state);

    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    tracing::info!(%bind_addr, "managez api listening");
    axum::serve(listener, app).await?;

    Ok(())
}

async fn config_otp(config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
    let db = managez_db::connect_and_migrate(&config.database_url).await?;
    let now = chrono::Utc::now();
    managez_db::config_otp::Entity::delete_many()
        .filter(managez_db::config_otp::Column::ExpiresAt.lte(now.fixed_offset()))
        .exec(&db)
        .await?;
    let token = crate::security::auth::generate_opaque_token();
    let row = managez_db::config_otp::ActiveModel {
        id: sea_orm::ActiveValue::Set(managez_core::next_id()),
        token_hash: sea_orm::ActiveValue::Set(crate::security::auth::hash_opaque_token(&token)),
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
                .unwrap_or_else(|_| EnvFilter::new("info,managez_server=debug,tower_http=info")),
        )
        .with(fmt::layer())
        .init();
}
