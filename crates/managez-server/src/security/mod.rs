pub mod auth;

use std::time::Duration;

use webauthn_rs::prelude::{Url, Webauthn, WebauthnBuilder};

use crate::config::Config;

/// Build the WebAuthn relying party from configured browser origins.
///
/// `WEBAUTHN_ORIGINS` overrides `ALLOWED_ORIGINS`; when neither is set we fall
/// back to the public URL or the local Vite dev origin. `WEBAUTHN_RP_ID`
/// defaults to the host name of the first origin.
pub fn build_webauthn(config: &Config) -> Result<Webauthn, String> {
    let mut origins: Vec<String> = if !config.webauthn_origins.is_empty() {
        config.webauthn_origins.clone()
    } else if !config.allowed_origins.is_empty() {
        config.allowed_origins.clone()
    } else if let Some(public_url) = &config.public_url {
        vec![public_url.clone()]
    } else {
        vec!["http://localhost:5173".to_owned()]
    };

    // The browser UI origin is normally the app origin. Keep a stable order
    // so the relying party id (and therefore registered passkeys) does not
    // change between restarts.
    origins.sort();
    origins.dedup();

    let primary = origins
        .first()
        .cloned()
        .unwrap_or_else(|| "http://localhost:5173".to_owned());
    let primary_url = Url::parse(&primary).map_err(|e| format!("invalid WebAuthn origin: {e}"))?;
    let rp_id = config
        .webauthn_rp_id
        .clone()
        .or_else(|| primary_url.host_str().map(str::to_owned))
        .ok_or_else(|| "WebAuthn origin must include a host name".to_owned())?;

    let mut builder = WebauthnBuilder::new(&rp_id, &primary_url)
        .map_err(|e| format!("invalid WebAuthn configuration: {e}"))?
        .rp_name("managez")
        .timeout(Duration::from_secs(120));
    for origin in origins.iter().skip(1) {
        let url = Url::parse(origin).map_err(|e| format!("invalid WebAuthn origin: {e}"))?;
        builder = builder.append_allowed_origin(&url);
    }
    builder
        .build()
        .map_err(|e| format!("failed to build WebAuthn configuration: {e}"))
}
