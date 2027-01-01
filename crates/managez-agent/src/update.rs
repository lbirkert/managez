use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use managez_core::{BUILD_VERSION, id::next_id};

use crate::config::AgentConfig;

pub const ENV_LAUNCHER: &str = "MANAGEZ_AGENT_LAUNCHER";
pub const ENV_CONFIG_JSON: &str = "MANAGEZ_AGENT_CONFIG_JSON";
pub const ENV_REMOVE_EXE: &str = "MANAGEZ_AGENT_REMOVE_EXE";
pub const ENV_CLEANUP_DIR: &str = "MANAGEZ_AGENT_CLEANUP_DIR";

const DEFAULT_RELEASE_BASE_URL: &str = "https://github.com/lbirkert/managez/releases/download";

#[derive(Debug, Clone)]
pub enum RunOrigin {
    /// Persistent agent started with `run --config <path>`.
    ConfigFile(PathBuf),
    /// Transient agent enrolled without writing a config file.
    Transient,
}

/// Returns the release target identifier for the current platform.
pub fn agent_target() -> Result<&'static str> {
    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        ("linux", "arm") => "linux-armv7",
        ("macos", "aarch64") => "macos-aarch64",
        ("macos", "x86_64") => "macos-x86_64",
        ("windows", "x86_64") => "windows-x86_64",
        ("windows", "aarch64") => "windows-aarch64",
        ("freebsd", "x86_64") => "bsd-x86_64",
        ("freebsd", "aarch64") => "bsd-aarch64",
        (os, arch) => bail!("no agent build target is defined for {os}/{arch}"),
    };
    Ok(target)
}

/// Fetches the server-matching agent binary, then replaces or re-executes the
/// current process with it. Only returns on error.
pub async fn update_and_reexec(
    config: &AgentConfig,
    origin: &RunOrigin,
    expected_version: &str,
) -> Result<()> {
    if expected_version.is_empty() || expected_version == BUILD_VERSION {
        return Ok(());
    }

    let target = agent_target()?;
    let work_dir = std::env::temp_dir().join(format!(
        "managez-agent-update-{}-{}-{}",
        std::process::id(),
        now_millis(),
        next_id()
    ));
    fs::create_dir_all(&work_dir)
        .with_context(|| format!("failed to create update directory {}", work_dir.display()))?;

    let exe_name = if cfg!(windows) {
        "managez-agent.exe"
    } else {
        "managez-agent"
    };
    let new_binary = work_dir.join(exe_name);

    if let Err(err) = acquire_binary(
        &config.server_url,
        target,
        expected_version,
        &work_dir,
        &new_binary,
    )
    .await
    {
        let _ = fs::remove_dir_all(&work_dir);
        return Err(err);
    }

    if !binary_matches(&new_binary, expected_version) {
        let _ = fs::remove_dir_all(&work_dir);
        bail!("downloaded agent binary does not report expected version {expected_version}");
    }

    let mut exec_path = new_binary.clone();
    let mut work_dir_removed = false;
    if matches!(origin, RunOrigin::ConfigFile(_))
        && let Ok(current_exe) = std::env::current_exe()
    {
        match replace_executable(&current_exe, &new_binary) {
            Ok(()) => {
                exec_path = current_exe;
                let _ = fs::remove_dir_all(&work_dir);
                work_dir_removed = true;
            }
            Err(err) => {
                tracing::warn!(
                    path = %current_exe.display(),
                    error = %err,
                    "could not replace the installed agent binary; running the updated binary from a temporary location"
                );
            }
        }
    }

    let result = reexec(
        &exec_path,
        config,
        origin,
        if work_dir_removed {
            None
        } else {
            Some(&work_dir)
        },
    );
    let _ = fs::remove_dir_all(&work_dir);
    result
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(300))
        .user_agent(format!("managez-agent/{BUILD_VERSION}"))
        .build()
        .context("failed to build update HTTP client")
}

async fn acquire_binary(
    server_url: &str,
    target: &str,
    expected_version: &str,
    work_dir: &Path,
    destination: &Path,
) -> Result<()> {
    let client = http_client()?;
    let release_base = std::env::var("MANAGEZ_RELEASE_BASE_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_RELEASE_BASE_URL.to_owned());
    let release_base = release_base.trim_end_matches('/');
    let release_version = expected_version
        .split('+')
        .next()
        .unwrap_or(expected_version);

    let mut asset_names = Vec::new();
    if cfg!(windows) {
        asset_names.push(format!("managez-agent-{target}.exe"));
    }
    asset_names.push(format!("managez-agent-{target}"));
    if !cfg!(windows) {
        asset_names.push(format!("managez-agent-{target}.exe"));
    }

    for tag in [format!("v{release_version}"), "main-nightly".to_owned()] {
        for asset in &asset_names {
            let url = format!("{release_base}/{tag}/{asset}");
            tracing::info!(%url, "trying release agent update");
            if download_file(&client, &url, destination).await.is_ok()
                && binary_matches(destination, expected_version)
            {
                return Ok(());
            }
            let _ = fs::remove_file(destination);
        }
    }

    tracing::info!(
        server = %server_url.trim_end_matches('/'),
        expected_version,
        "building matching agent from server source archive"
    );
    build_from_source(
        &client,
        server_url.trim_end_matches('/'),
        expected_version,
        work_dir,
        destination,
    )
    .await
}

async fn download_file(client: &reqwest::Client, url: &str, destination: &Path) -> Result<()> {
    let response = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("failed to request {url}"))?;
    if !response.status().is_success() {
        bail!("{url} returned HTTP {}", response.status());
    }
    let bytes = response
        .bytes()
        .await
        .with_context(|| format!("failed to read response from {url}"))?;
    if bytes.is_empty() {
        bail!("{url} returned an empty body");
    }
    fs::write(destination, &bytes)
        .with_context(|| format!("failed to write {}", destination.display()))?;
    make_executable(destination)?;
    Ok(())
}

fn make_executable(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(path)?.permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions)?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn binary_matches(path: &Path, expected_version: &str) -> bool {
    Command::new(path)
        .arg("--version")
        .output()
        .map(|output| {
            String::from_utf8_lossy(&output.stdout).contains(expected_version)
                || String::from_utf8_lossy(&output.stderr).contains(expected_version)
        })
        .unwrap_or(false)
}

async fn build_from_source(
    client: &reqwest::Client,
    server_url: &str,
    expected_version: &str,
    work_dir: &Path,
    destination: &Path,
) -> Result<()> {
    let archive = work_dir.join("agent-source.zip");
    let source_url = format!("{server_url}/api/agent/source.zip");
    download_file(client, &source_url, &archive).await?;

    let source_dir = work_dir.join("source");
    fs::create_dir_all(&source_dir)?;
    extract_zip(&archive, &source_dir)?;

    let target_dir = work_dir.join("cargo-target");
    let manifest = source_dir.join("Cargo.toml");
    let output = Command::new("cargo")
        .arg("build")
        .arg("--release")
        .arg("--quiet")
        .arg("--manifest-path")
        .arg(&manifest)
        .arg("-p")
        .arg("managez-agent")
        .env("CARGO_TARGET_DIR", &target_dir)
        .env("MANAGEZ_BUILD_VERSION", expected_version)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .context("failed to run cargo; install Rust to enable source-built agent updates")?;
    if !output.status.success() {
        bail!(
            "cargo build failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }

    let exe_name = if cfg!(windows) {
        "managez-agent.exe"
    } else {
        "managez-agent"
    };
    let built = target_dir.join("release").join(exe_name);
    fs::copy(&built, destination).with_context(|| format!("failed to copy {}", built.display()))?;
    make_executable(destination)?;
    Ok(())
}

fn extract_zip(archive: &Path, destination: &Path) -> Result<()> {
    if let Ok(status) = Command::new("unzip")
        .arg("-q")
        .arg(archive)
        .arg("-d")
        .arg(destination)
        .status()
        && status.success()
    {
        return Ok(());
    }
    if let Ok(status) = Command::new("busybox")
        .arg("unzip")
        .arg("-q")
        .arg(archive)
        .arg("-d")
        .arg(destination)
        .status()
        && status.success()
    {
        return Ok(());
    }
    #[cfg(windows)]
    {
        let script = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            archive.display().to_string().replace('\'', "''"),
            destination.display().to_string().replace('\'', "''")
        );
        if let Ok(status) = Command::new("powershell")
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &script,
            ])
            .status()
            && status.success()
        {
            return Ok(());
        }
    }
    bail!("unzip is required to extract the agent source archive")
}

fn replace_executable(current_exe: &Path, new_binary: &Path) -> Result<()> {
    let parent = current_exe
        .parent()
        .context("current executable has no parent directory")?;
    let staged = parent.join(format!(".managez-agent-update-{}", next_id()));
    fs::copy(new_binary, &staged)
        .with_context(|| format!("failed to stage update at {}", staged.display()))?;
    make_executable(&staged)?;

    #[cfg(windows)]
    {
        let old = current_exe.with_extension("old.exe");
        let _ = fs::remove_file(&old);
        fs::rename(current_exe, &old).with_context(|| {
            format!(
                "failed to move running executable {} aside",
                current_exe.display()
            )
        })?;
        if let Err(err) = fs::rename(&staged, current_exe) {
            let _ = fs::rename(&old, current_exe);
            let _ = fs::remove_file(&staged);
            return Err(err).with_context(|| {
                format!(
                    "failed to install updated executable {}",
                    current_exe.display()
                )
            });
        }
    }
    #[cfg(not(windows))]
    {
        if let Err(err) = fs::rename(&staged, current_exe) {
            let _ = fs::remove_file(&staged);
            return Err(err).with_context(|| {
                format!(
                    "failed to install updated executable {}",
                    current_exe.display()
                )
            });
        }
    }
    Ok(())
}

fn reexec(
    exec_path: &Path,
    config: &AgentConfig,
    origin: &RunOrigin,
    cleanup_dir: Option<&Path>,
) -> Result<()> {
    let mut command = Command::new(exec_path);
    command.env_remove(ENV_LAUNCHER);
    command.env_remove(ENV_REMOVE_EXE);
    command.env_remove(ENV_CLEANUP_DIR);
    match origin {
        RunOrigin::ConfigFile(path) => {
            command.arg("--config").arg(path).arg("run");
            command.env_remove(ENV_CONFIG_JSON);
        }
        RunOrigin::Transient => {
            command.arg("run");
            command.env(
                ENV_CONFIG_JSON,
                serde_json::to_string(config)
                    .context("failed to serialize transient agent config")?,
            );
            #[cfg(unix)]
            command.env(ENV_REMOVE_EXE, exec_path);
        }
    }
    #[cfg(unix)]
    if let Some(cleanup_dir) = cleanup_dir {
        command.env(ENV_CLEANUP_DIR, cleanup_dir);
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = command.exec();
        bail!(
            "failed to execute updated agent {}: {error}",
            exec_path.display()
        );
    }
    #[cfg(not(unix))]
    {
        let status = command
            .status()
            .with_context(|| format!("failed to execute updated agent {}", exec_path.display()))?;
        if let Some(cleanup_dir) = cleanup_dir {
            let _ = fs::remove_dir_all(cleanup_dir);
        }
        std::process::exit(status.code().unwrap_or(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_a_target_for_the_current_platform() {
        let target = agent_target().expect("supported build platform");
        assert!(target.contains('-'));
    }

    #[test]
    fn build_version_is_non_empty() {
        assert!(!BUILD_VERSION.is_empty());
    }
}
