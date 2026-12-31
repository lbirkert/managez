use std::process::Stdio;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::auth::AuthSession;
use crate::authz::audit;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

const NIGHTLY_TAG: &str = "main-nightly";

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    published_at: Option<DateTime<FixedOffset>>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    target_commitish: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ReleaseInfo {
    channel: &'static str,
    tag: String,
    version: String,
    name: Option<String>,
    published_at: Option<DateTime<FixedOffset>>,
    commit: Option<String>,
    up_to_date: bool,
}

#[derive(Debug, Serialize)]
pub struct ServerUpdateStatus {
    current_version: String,
    current_commit: Option<String>,
    can_update: bool,
    helper_path: String,
    stable: Option<ReleaseInfo>,
    nightly: Option<ReleaseInfo>,
    check_error: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TriggerServerUpdateRequest {
    pub tag: String,
}

pub async fn get_server_update(
    State(state): State<AppState>,
    auth_session: AuthSession,
) -> ApiResult<Json<ServerUpdateStatus>> {
    ensure_server_admin(&auth_session)?;
    let can_update = state.config.update_helper.is_file();
    let client = github_client(&state)?;
    let mut check_errors = Vec::new();

    let stable = match fetch_release(&client, &state, "latest").await {
        Ok(release) => Some(release_info("stable", release, false)),
        Err(err) => {
            check_errors.push(format!("stable: {err}"));
            None
        }
    };
    let nightly = match fetch_release(&client, &state, &format!("tags/{NIGHTLY_TAG}")).await {
        Ok(release) => Some(release_info("nightly", release, true)),
        Err(err) => {
            check_errors.push(format!("nightly: {err}"));
            None
        }
    };

    Ok(Json(ServerUpdateStatus {
        current_version: mangez_core::BUILD_VERSION.to_owned(),
        current_commit: current_commit().map(str::to_owned),
        can_update,
        helper_path: state.config.update_helper.display().to_string(),
        stable,
        nightly,
        check_error: if check_errors.is_empty() {
            None
        } else {
            Some(check_errors.join("; "))
        },
    }))
}

pub async fn trigger_server_update(
    State(state): State<AppState>,
    auth_session: AuthSession,
    Json(payload): Json<TriggerServerUpdateRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    ensure_server_admin(&auth_session)?;
    let tag = payload.tag.trim();
    validate_update_tag(tag)?;
    if !state.config.update_helper.is_file() {
        return Err(ApiError::Conflict(
            "server updates from the web UI require a systemd installation created by install-server.sh"
                .to_owned(),
        ));
    }

    let helper = state.config.update_helper.clone();
    let tag_owned = tag.to_owned();
    let command_tag = tag_owned.clone();
    let spawned = tokio::spawn(async move {
        let sudo_available = tokio::process::Command::new("sudo")
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .is_ok();
        let mut command = if sudo_available {
            let mut c = tokio::process::Command::new("sudo");
            c.arg("-n").arg(&helper);
            c
        } else {
            tokio::process::Command::new(&helper)
        };
        command
            .arg(&command_tag)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        match command.spawn() {
            Ok(mut child) => {
                let _ = child.wait().await;
            }
            Err(err) => {
                tracing::error!(error = %err, "failed to start server update helper");
            }
        }
    });

    // Give the helper a moment to fail immediately (sudo permissions, missing
    // systemd-run, etc.) without blocking the request for the whole download.
    tokio::time::sleep(Duration::from_millis(250)).await;
    if spawned.is_finished() {
        tracing::warn!(tag = %tag_owned, "server update helper exited immediately");
    }

    audit(
        &state.db,
        None,
        Some(auth_session.user.id),
        "server.update",
        Some(tag_owned.clone()),
        json!({
            "tag": tag_owned,
            "from_version": mangez_core::BUILD_VERSION,
        }),
    )
    .await;

    Ok((
        StatusCode::ACCEPTED,
        Json(json!({
            "ok": true,
            "tag": tag,
            "version": tag.trim_start_matches('v'),
            "message": "Server update started. The server will restart automatically.",
        })),
    ))
}

fn ensure_server_admin(auth_session: &AuthSession) -> ApiResult<()> {
    if auth_session.user.is_server_admin {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

fn validate_update_tag(tag: &str) -> ApiResult<()> {
    let valid = tag == NIGHTLY_TAG
        || (tag.starts_with('v')
            && tag.len() <= 100
            && tag[1..]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-')));
    if valid {
        Ok(())
    } else {
        Err(ApiError::Validation("invalid release tag".to_owned()))
    }
}

fn current_commit() -> Option<&'static str> {
    mangez_core::BUILD_VERSION
        .split_once('+')
        .map(|(_, commit)| commit)
        .filter(|commit| !commit.is_empty())
}

fn release_commit(release: &GithubRelease) -> Option<String> {
    if let Some(body) = &release.body {
        for line in body.lines() {
            if let Some(value) = line.trim().strip_prefix("Commit:") {
                let commit = value.trim();
                if commit.len() >= 7 && commit.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Some(commit.to_ascii_lowercase());
                }
            }
        }
    }
    release
        .target_commitish
        .as_deref()
        .map(str::trim)
        .filter(|value| value.len() >= 7 && value.chars().all(|c| c.is_ascii_hexdigit()))
        .map(|value| value.to_ascii_lowercase())
}

fn release_info(channel: &'static str, release: GithubRelease, nightly: bool) -> ReleaseInfo {
    let base_version = release.tag_name.trim_start_matches('v').to_owned();
    let commit = release_commit(&release);
    let up_to_date = if nightly {
        match (current_commit(), commit.as_deref()) {
            (Some(current), Some(latest)) => {
                !current.is_empty() && latest.starts_with(&current.to_ascii_lowercase())
            }
            _ => false,
        }
    } else {
        base_version == current_base_version()
    };
    ReleaseInfo {
        channel,
        tag: release.tag_name,
        version: base_version,
        name: release.name,
        published_at: release.published_at,
        commit,
        up_to_date,
    }
}

fn current_base_version() -> &'static str {
    mangez_core::BUILD_VERSION
        .split_once('+')
        .map(|(base, _)| base)
        .unwrap_or(mangez_core::BUILD_VERSION)
}

fn github_client(state: &AppState) -> ApiResult<reqwest::Client> {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::ACCEPT,
        reqwest::header::HeaderValue::from_static("application/vnd.github+json"),
    );
    headers.insert(
        reqwest::header::USER_AGENT,
        reqwest::header::HeaderValue::from_str(&format!(
            "mangez-server/{}",
            mangez_core::BUILD_VERSION
        ))
        .unwrap_or_else(|_| reqwest::header::HeaderValue::from_static("mangez-server")),
    );
    if let Some(token) = &state.config.github_token {
        if let Ok(value) = reqwest::header::HeaderValue::from_str(&format!("Bearer {token}")) {
            headers.insert(reqwest::header::AUTHORIZATION, value);
        }
    }
    reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .default_headers(headers)
        .build()
        .map_err(|err| ApiError::Internal(anyhow::anyhow!(err)))
}

async fn fetch_release(
    client: &reqwest::Client,
    state: &AppState,
    endpoint: &str,
) -> Result<GithubRelease, String> {
    let url = format!(
        "{}/repos/{}/releases/{}",
        state.config.release_api_url, state.config.release_repo, endpoint
    );
    let response = client
        .get(&url)
        .send()
        .await
        .map_err(|err| format!("request failed: {err}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("GitHub API returned {status}"));
    }
    response
        .json::<GithubRelease>()
        .await
        .map_err(|err| format!("invalid response: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_update_tags() {
        assert!(validate_update_tag("main-nightly").is_ok());
        assert!(validate_update_tag("v0.1.0").is_ok());
        assert!(validate_update_tag("v1.2.3-rc.1").is_ok());
        assert!(validate_update_tag("").is_err());
        assert!(validate_update_tag("0.1.0").is_err());
        assert!(validate_update_tag("v1.2.3; rm -rf /").is_err());
        assert!(validate_update_tag("v1.2.3\nlatest").is_err());
    }

    #[test]
    fn parses_release_commit_from_body() {
        let release = GithubRelease {
            tag_name: "main-nightly".to_owned(),
            name: None,
            published_at: None,
            body: Some(
                "Automated prerelease\n\nCommit: 0123456789abcdef0123456789abcdef01234567\n"
                    .to_owned(),
            ),
            target_commitish: Some("main".to_owned()),
        };
        assert_eq!(
            release_commit(&release).as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
    }
}
