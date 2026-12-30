use async_trait::async_trait;

/// Identity resolved by an external authentication backend (OIDC, SAML, ...).
#[derive(Debug, Clone)]
pub struct ExternalIdentity {
    pub provider: String,
    pub subject: String,
    pub email: String,
    pub display_name: Option<String>,
}

/// Extension point for SSO. Local password auth is handled separately;
/// future OIDC/SAML integrations implement this trait and map the returned
/// identity onto a local user via `user_identities`.
#[async_trait]
pub trait IdentityProvider: Send + Sync {
    fn name(&self) -> &str;
    async fn authorize_url(&self, state: &str) -> Result<String, String>;
    async fn exchange_code(&self, code: &str) -> Result<ExternalIdentity, String>;
}
