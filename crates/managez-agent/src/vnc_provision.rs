use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::net::TcpStream;
use tokio::process::{Child, Command};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VncEndpoint {
    pub host: String,
    pub port: u16,
}

impl VncEndpoint {
    pub fn parse(target: &str) -> Option<Self> {
        let (host, port) = target.trim().rsplit_once(':')?;
        let host = host
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_ascii_lowercase();
        let port: u16 = port.parse().ok()?;
        if host.is_empty() || port == 0 {
            return None;
        }
        Some(Self { host, port })
    }

    pub fn is_loopback(&self) -> bool {
        matches!(
            self.host.as_str(),
            "127.0.0.1" | "localhost" | "::1" | "0:0:0:0:0:0:0:1"
        ) || self
            .host
            .parse::<std::net::IpAddr>()
            .map(|ip| ip.is_loopback())
            .unwrap_or(false)
    }
}

/// Makes sure a local VNC server is listening, starting or provisioning one
/// on demand when the agent is allowed to.
pub struct VncProvisioner {
    children: Vec<Child>,
    last_error: Option<(Instant, String)>,
    #[cfg(target_os = "macos")]
    macos_prepared: bool,
}

impl VncProvisioner {
    pub fn new() -> Self {
        Self {
            children: Vec::new(),
            last_error: None,
            #[cfg(target_os = "macos")]
            macos_prepared: false,
        }
    }

    /// Called before the first connection attempt. On macOS, Screen Sharing is
    /// socket-activated and must be spawned by launchd in viewer context;
    /// force-starting it with `launchctl kickstart` spawns ScreenCaptureKit
    /// without a shareable display, yielding a black frame. Reset any such
    /// force-started daemon once per agent process and let launchd spawn the
    /// daemon on demand when the viewer connects.
    pub async fn prepare(&mut self, target: &str, auto_provision: bool) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        {
            if !auto_provision || self.macos_prepared {
                return Ok(());
            }
            let Some(endpoint) = VncEndpoint::parse(target) else {
                return Ok(());
            };
            if !endpoint.is_loopback() || endpoint.port != 5900 {
                return Ok(());
            }
            self.macos_prepared = true;
            if !is_root().await {
                return Ok(());
            }
            normalize_macos_screen_sharing().await
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (target, auto_provision);
            Ok(())
        }
    }

    pub async fn ensure(&mut self, target: &str, password: Option<&str>) -> Result<(), String> {
        let endpoint = VncEndpoint::parse(target)
            .ok_or_else(|| format!("invalid local VNC target: {target}"))?;
        if !endpoint.is_loopback() {
            return Err(format!(
                "automatic VNC setup only applies to local targets, not {target}"
            ));
        }
        self.prune_children();
        if port_open(target).await {
            return Ok(());
        }
        if let Some((at, err)) = &self.last_error {
            if at.elapsed() < Duration::from_secs(20) {
                return Err(err.clone());
            }
        }

        let result = self.provision_platform(&endpoint, password).await;
        match result {
            Ok(()) => {
                self.last_error = None;
                Ok(())
            }
            Err(err) => {
                self.last_error = Some((Instant::now(), err.clone()));
                Err(err)
            }
        }
    }

    fn prune_children(&mut self) {
        let mut alive = Vec::with_capacity(self.children.len());
        for mut child in self.children.drain(..) {
            match child.try_wait() {
                Ok(Some(status)) => {
                    tracing::debug!(%status, "managed VNC helper exited");
                }
                Ok(None) => alive.push(child),
                Err(err) => {
                    tracing::warn!(error = %err, "failed to check managed VNC helper");
                    alive.push(child);
                }
            }
        }
        self.children = alive;
    }

    #[cfg(target_os = "linux")]
    async fn provision_platform(
        &mut self,
        endpoint: &VncEndpoint,
        password: Option<&str>,
    ) -> Result<(), String> {
        ensure_linux_vnc_binaries().await?;

        let raw_display = detect_linux_display();
        let spawned_virtual = raw_display.is_none();
        let display = if let Some(display) = raw_display {
            display
        } else {
            let (display, child) = start_xvfb().await?;
            self.children.push(child);
            display
        };

        let x11vnc = find_in_path("x11vnc")
            .ok_or_else(|| "x11vnc is not installed or not in PATH".to_owned())?;
        let target = format!("127.0.0.1:{}", endpoint.port);
        let mut command = Command::new(&x11vnc);
        command
            .arg("-display")
            .arg(&display)
            .arg("-rfbport")
            .arg(endpoint.port.to_string())
            .arg("-localhost")
            .arg("-forever")
            .arg("-shared")
            .arg("-noxdamage");
        if !spawned_virtual {
            command.arg("-auth").arg("guess");
        }
        if let Some(password) = password.filter(|value| !value.is_empty()) {
            command.arg("-passwd").arg(password);
        } else {
            command.arg("-nopw");
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);

        let mut child = command
            .spawn()
            .map_err(|err| format!("failed to start x11vnc: {err}"))?;
        if let Err(err) = wait_for_port_or_child(&target, Duration::from_secs(8), &mut child).await
        {
            let _ = child.kill().await;
            return Err(err);
        }
        let display_name = display.clone();
        tracing::info!(display = %display_name, port = endpoint.port, "started managed x11vnc server");
        self.children.push(child);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    async fn provision_platform(
        &mut self,
        endpoint: &VncEndpoint,
        password: Option<&str>,
    ) -> Result<(), String> {
        if endpoint.port != 5900 {
            return Err("macOS Screen Sharing needs port 5900".to_owned());
        }
        if !is_root().await {
            return Err("macOS Screen Sharing requires root (system/transient-root)".to_owned());
        }
        if !self.macos_prepared {
            self.macos_prepared = true;
            normalize_macos_screen_sharing().await?;
        }
        if let Some(password) = password.filter(|value| !value.is_empty()) {
            let kickstart = "/System/Library/CoreServices/RemoteManagement/ARDAgent.app/Contents/Resources/kickstart";
            if Path::new(kickstart).exists() {
                let _ = run_command(
                    kickstart,
                    &[
                        "-activate",
                        "-configure",
                        "-access",
                        "-on",
                        "-clientopts",
                        "-setvnclegacy",
                        "-vnclegacy",
                        "yes",
                        "-setvncpw",
                        "-vncpw",
                        password,
                        "-restart",
                        "-agent",
                        "-privs",
                        "-all",
                    ],
                    60,
                )
                .await;
            }
        }
        wait_for_port(
            &format!("127.0.0.1:{}", endpoint.port),
            Duration::from_secs(10),
        )
        .await
    }

    #[cfg(windows)]
    async fn provision_platform(
        &mut self,
        endpoint: &VncEndpoint,
        _password: Option<&str>,
    ) -> Result<(), String> {
        let target = format!("127.0.0.1:{}", endpoint.port);
        for service in ["tvnserver", "uvnc_service", "winvnc"] {
            let _ = run_command("sc.exe", &["start", service], 20).await;
            if wait_for_port(&target, Duration::from_secs(2)).await.is_ok() {
                tracing::info!(service, "started local VNC service");
                return Ok(());
            }
        }
        Err(
            "no local VNC server is running; automatic VNC installation is not yet supported on Windows. Install TightVNC or UltraVNC and set vnc_target."
                .to_owned(),
        )
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    async fn provision_platform(
        &mut self,
        _endpoint: &VncEndpoint,
        _password: Option<&str>,
    ) -> Result<(), String> {
        Err(
            "automatic VNC server setup is not supported on this platform; start a VNC server and set vnc_target."
                .to_owned(),
        )
    }
}

async fn port_open(target: &str) -> bool {
    matches!(
        tokio::time::timeout(Duration::from_millis(700), TcpStream::connect(target)).await,
        Ok(Ok(_))
    )
}

/// Reset macOS Screen Sharing to socket activation. Do not call
/// `launchctl kickstart -k system/com.apple.screensharing`: that spawns the
/// sharing agent outside a viewer connection, where ScreenCaptureKit returns
/// no shareable content and the client shows a black screen. `launchctl
/// bootstrap` registers the socket, and launchd starts the daemon in the
/// correct context when a viewer connects.
#[cfg(target_os = "macos")]
async fn normalize_macos_screen_sharing() -> Result<(), String> {
    let plist = "/System/Library/LaunchDaemons/com.apple.screensharing.plist";
    if !Path::new(plist).exists() {
        return Err("macOS Screen Sharing service not found".to_owned());
    }
    let _ = run_command(
        "launchctl",
        &["enable", "system/com.apple.screensharing"],
        20,
    )
    .await;
    // Drop any previously force-started instance together with its stale job.
    let _ = run_command(
        "launchctl",
        &["bootout", "system/com.apple.screensharing"],
        20,
    )
    .await;
    if let Err(err) = run_command("launchctl", &["bootstrap", "system", plist], 20).await {
        if let Err(load_err) = run_command("launchctl", &["load", "-w", plist], 20).await {
            tracing::warn!(error = %err, load_error = %load_err, "failed to bootstrap macOS Screen Sharing");
        }
    }
    // A legacy VNC viewer (like noVNC) connects without a username, so without
    // this Screen Sharing would open a fresh login-window session instead of
    // streaming the logged-in console.
    let _ = run_command(
        "defaults",
        &[
            "write",
            "/Library/Preferences/com.apple.RemoteManagement",
            "VNCAlwaysStartOnConsole",
            "-bool",
            "true",
        ],
        20,
    )
    .await;
    Ok(())
}

#[cfg(any(target_os = "macos", windows))]
async fn wait_for_port(target: &str, timeout: Duration) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        if port_open(target).await {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("VNC server did not start listening on {target}"));
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

async fn wait_for_port_or_child(
    target: &str,
    timeout: Duration,
    child: &mut Child,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        if port_open(target).await {
            return Ok(());
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("VNC server exited before listening: {status}"));
        }
        if Instant::now() >= deadline {
            return Err(format!("VNC server did not start listening on {target}"));
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn find_in_path(binary: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(binary);
        let Ok(meta) = std::fs::metadata(&candidate) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o111 == 0 {
                continue;
            }
        }
        return Some(candidate);
    }
    None
}

async fn run_command(program: &str, args: &[&str], timeout_secs: u64) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args);
    #[cfg(target_os = "linux")]
    command.env("DEBIAN_FRONTEND", "noninteractive");
    let future = command.output();
    let output = match tokio::time::timeout(Duration::from_secs(timeout_secs), future).await {
        Ok(Ok(output)) => output,
        Ok(Err(err)) => return Err(format!("failed to run {program}: {err}")),
        Err(_) => return Err(format!("{program} timed out after {timeout_secs}s")),
    };
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail: String = stderr.trim().chars().take(500).collect();
    if detail.is_empty() {
        Err(format!("{program} exited with {}", output.status))
    } else {
        Err(format!("{program} failed ({}): {detail}", output.status))
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn is_root() -> bool {
    match Command::new("id").arg("-u").output().await {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).trim() == "0"
        }
        _ => false,
    }
}

#[cfg(target_os = "linux")]
fn detect_linux_display() -> Option<String> {
    if let Ok(display) = std::env::var("DISPLAY") {
        let display = display.trim();
        if !display.is_empty() {
            return Some(display.to_owned());
        }
    }
    for number in 0..=32 {
        if Path::new(&format!("/tmp/.X11-unix/X{number}")).exists() {
            return Some(format!(":{number}"));
        }
    }
    None
}

#[cfg(target_os = "linux")]
async fn ensure_linux_vnc_binaries() -> Result<(), String> {
    let need_x11vnc = find_in_path("x11vnc").is_none();
    let need_xvfb = detect_linux_display().is_none() && find_in_path("Xvfb").is_none();
    if !need_x11vnc && !need_xvfb {
        return Ok(());
    }
    if !is_root().await {
        let mut missing = Vec::new();
        if need_x11vnc {
            missing.push("x11vnc");
        }
        if need_xvfb {
            missing.push("Xvfb");
        }
        return Err(format!(
            "{} missing and the agent is not running as root, so it cannot install them automatically; install them or run the agent in system mode",
            missing.join(" and ")
        ));
    }
    install_linux_vnc_packages().await?;
    if find_in_path("x11vnc").is_none() {
        return Err("x11vnc is still missing after installing packages".to_owned());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
async fn install_linux_vnc_packages() -> Result<(), String> {
    if find_in_path("apt-get").is_some() {
        let install_args = ["install", "-y", "--no-install-recommends", "x11vnc", "xvfb"];
        if let Err(first) = run_command("apt-get", &install_args, 300).await {
            run_command("apt-get", &["update"], 180).await?;
            run_command("apt-get", &install_args, 300).await?;
            tracing::debug!(error = %first, "retried apt-get install after update");
        }
        return Ok(());
    }
    if find_in_path("dnf").is_some() {
        return run_command(
            "dnf",
            &["install", "-y", "x11vnc", "xorg-x11-server-Xvfb"],
            300,
        )
        .await;
    }
    if find_in_path("yum").is_some() {
        return run_command(
            "yum",
            &["install", "-y", "x11vnc", "xorg-x11-server-Xvfb"],
            300,
        )
        .await;
    }
    if find_in_path("pacman").is_some() {
        return run_command(
            "pacman",
            &["-S", "--noconfirm", "x11vnc", "xorg-server-xvfb"],
            300,
        )
        .await;
    }
    if find_in_path("zypper").is_some() {
        return run_command(
            "zypper",
            &["--non-interactive", "install", "x11vnc", "xvfb"],
            300,
        )
        .await;
    }
    if find_in_path("apk").is_some() {
        return run_command("apk", &["add", "--no-cache", "x11vnc", "xvfb"], 300).await;
    }
    Err("x11vnc/Xvfb are missing and no supported package manager (apt, dnf, yum, pacman, zypper, apk) was found".to_owned())
}

#[cfg(target_os = "linux")]
async fn start_xvfb() -> Result<(String, Child), String> {
    let xvfb = find_in_path("Xvfb")
        .ok_or_else(|| "Xvfb is not installed and no graphical display is available".to_owned())?;
    for number in 90..=110 {
        let socket = format!("/tmp/.X11-unix/X{number}");
        let lock = format!("/tmp/.X{number}-lock");
        if Path::new(&socket).exists() || Path::new(&lock).exists() {
            continue;
        }
        let mut command = Command::new(&xvfb);
        command
            .arg(format!(":{number}"))
            .arg("-screen")
            .arg("0")
            .arg("1920x1080x24")
            .arg("-nolisten")
            .arg("tcp")
            .arg("-ac")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = command
            .spawn()
            .map_err(|err| format!("failed to start Xvfb: {err}"))?;
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            if Path::new(&socket).exists() {
                tracing::info!(display = number, "started virtual X display with Xvfb");
                return Ok((format!(":{number}"), child));
            }
            if let Ok(Some(status)) = child.try_wait() {
                tracing::warn!(%status, display = number, "Xvfb exited before creating display");
                break;
            }
            if Instant::now() >= deadline {
                let _ = child.kill().await;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    Err("unable to start a virtual X display with Xvfb".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_local_targets() {
        let endpoint = VncEndpoint::parse("127.0.0.1:5900").expect("parse");
        assert_eq!(endpoint.host, "127.0.0.1");
        assert_eq!(endpoint.port, 5900);
        assert!(endpoint.is_loopback());

        let endpoint = VncEndpoint::parse("[::1]:5901").expect("parse ipv6");
        assert_eq!(endpoint.host, "::1");
        assert_eq!(endpoint.port, 5901);
        assert!(endpoint.is_loopback());

        let endpoint = VncEndpoint::parse("10.0.0.5:5900").expect("parse remote");
        assert!(!endpoint.is_loopback());
        assert!(VncEndpoint::parse("missing-port").is_none());
        assert!(VncEndpoint::parse("127.0.0.1:0").is_none());
    }

    #[tokio::test]
    async fn accepts_already_listening_local_target() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let target = listener.local_addr().expect("addr").to_string();
        let mut provisioner = VncProvisioner::new();
        provisioner.ensure(&target, None).await.expect("listener");
    }

    #[tokio::test]
    async fn refuses_to_provision_remote_targets() {
        let mut provisioner = VncProvisioner::new();
        let err = provisioner
            .ensure("192.0.2.10:5900", None)
            .await
            .expect_err("remote target");
        assert!(err.contains("local targets"), "{err}");
    }
}
