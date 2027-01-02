//! Agent install/uninstall script and binary version endpoints.

use super::*;

pub async fn install_script(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let base = request_base_url(&state, &headers);
    let script = render_server_url(
        include_str!("../../../../../scripts/install-agent.sh"),
        &base,
        false,
    );
    (
        [(header::CONTENT_TYPE, "text/x-shellscript; charset=utf-8")],
        script,
    )
        .into_response()
}

pub async fn uninstall_script() -> Response {
    (
        [(header::CONTENT_TYPE, "text/x-shellscript; charset=utf-8")],
        include_str!("../../../../../scripts/uninstall-agent.sh"),
    )
        .into_response()
}

pub async fn install_script_windows(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let base = request_base_url(&state, &headers);
    let script = render_server_url(
        include_str!("../../../../../scripts/install-agent.ps1"),
        &base,
        true,
    );
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        script,
    )
        .into_response()
}

pub async fn agent_source_archive() -> Response {
    let bytes: &'static [u8] = include_bytes!(concat!(env!("OUT_DIR"), "/agent-source.zip"));
    (
        [
            (header::CONTENT_TYPE, "application/zip"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"managez-agent-source.zip\"",
            ),
        ],
        bytes,
    )
        .into_response()
}

pub async fn uninstall_script_windows() -> Response {
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        include_str!("../../../../../scripts/uninstall-agent.ps1"),
    )
        .into_response()
}

fn agent_target_filename(target: &str) -> Option<String> {
    AGENT_TARGETS
        .iter()
        .any(|(known, _)| *known == target)
        .then(|| format!("managez-agent-{target}"))
}

/// Returns the agent version matching the server for a binary target.
/// Launchers call this on every start so they can download or build the
/// matching agent binary whenever the server is updated. The server does not
/// need to ship prebuilt binaries for this endpoint to answer.
pub async fn agent_binary_version(Path(target): Path<String>) -> ApiResult<Response> {
    agent_target_filename(&target).ok_or(ApiError::NotFound)?;

    Ok((
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        managez_core::BUILD_VERSION,
    )
        .into_response())
}
