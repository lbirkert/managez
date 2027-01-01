use std::env;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    pub bind_addr: String,
    pub database_url: String,
    pub session_ttl_days: i64,
    pub cookie_secure: bool,
    pub allowed_origins: Vec<String>,
    /// Browser/agent-reachable base URL of this server, e.g. https://managez.example.com.
    pub public_url: Option<String>,
    /// Browser origins allowed to use passkeys. Defaults to ALLOWED_ORIGINS.
    pub webauthn_origins: Vec<String>,
    /// Optional explicit relying-party ID (usually the host of the web origin).
    pub webauthn_rp_id: Option<String>,
    /// Optional directory containing the static web frontend build.
    pub web_dir: Option<PathBuf>,
    /// Root helper installed by install-server.sh for web-triggered updates.
    pub update_helper: PathBuf,
    /// GitHub repository used to check for server releases.
    pub release_repo: String,
    /// Optional GitHub API base URL (useful for testing/self-hosted proxies).
    pub release_api_url: String,
    /// Optional GitHub token used when checking releases.
    pub github_token: Option<String>,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let database_url =
            env::var("DATABASE_URL").map_err(|_| "DATABASE_URL is required".to_owned())?;
        let bind_addr = env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_owned());
        let session_ttl_days = env::var("SESSION_TTL_DAYS")
            .ok()
            .map(|v| v.parse::<i64>().map_err(|_| "invalid SESSION_TTL_DAYS"))
            .transpose()?
            .unwrap_or(14);
        let cookie_secure = env::var("COOKIE_SECURE")
            .map(|v| matches!(v.as_str(), "1" | "true" | "TRUE" | "yes"))
            .unwrap_or(false);
        let allowed_origins = env::var("ALLOWED_ORIGINS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        let public_url = env::var("PUBLIC_URL")
            .ok()
            .map(|v| v.trim().trim_end_matches('/').to_owned())
            .filter(|v| !v.is_empty());
        let webauthn_origins = env::var("WEBAUTHN_ORIGINS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_end_matches('/').to_owned())
            .collect();
        let webauthn_rp_id = env::var("WEBAUTHN_RP_ID")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty());
        let web_dir = env::var("WEB_DIR")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let update_helper = env::var("MANAGEZ_UPDATE_HELPER")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/usr/local/lib/managez-update"));
        let release_repo = env::var("MANAGEZ_RELEASE_REPO")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "lbirkert/managez".to_owned());
        let release_api_url = env::var("MANAGEZ_RELEASE_API_URL")
            .ok()
            .map(|v| v.trim().trim_end_matches('/').to_owned())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "https://api.github.com".to_owned());
        let github_token = env::var("GITHUB_TOKEN")
            .ok()
            .or_else(|| env::var("MANAGEZ_GITHUB_TOKEN").ok())
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty());
        Ok(Self {
            bind_addr,
            database_url,
            session_ttl_days,
            cookie_secure,
            allowed_origins,
            public_url,
            webauthn_origins,
            webauthn_rp_id,
            web_dir,
            update_helper,
            release_repo,
            release_api_url,
            github_token,
        })
    }
}
