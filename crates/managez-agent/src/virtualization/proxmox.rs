//! Proxmox VE resource discovery, actions, and LXC file operations.

use super::*;

pub(super) async fn collect_proxmox() -> Result<VirtualizationSnapshot, String> {
    let version_value = run_proxmox_command(&["get", "/version", "--output-format", "json"])
        .await
        .ok();
    let version = version_value.as_ref().and_then(|value| {
        value["version"]
            .as_str()
            .or_else(|| value["release"].as_str())
            .map(str::to_owned)
    });
    let info = collect_proxmox_info(version_value.as_ref()).await;
    let value = run_proxmox_command(&[
        "get",
        "/cluster/resources",
        "--type",
        "vm",
        "--output-format",
        "json",
    ])
    .await
    .map_err(|err| format!("failed to list Proxmox resources: {err}"))?;
    let items = value
        .as_array()
        .ok_or_else(|| "unexpected Proxmox resources response".to_owned())?;

    let mut resources = Vec::with_capacity(items.len());
    for item in items {
        let Some(provider_id) = item["id"].as_str() else {
            continue;
        };
        let resource_type = item["type"].as_str().unwrap_or("qemu");
        let vmid = item["vmid"].as_u64().map(|value| value as u32);
        let node = item["node"].as_str().map(str::to_owned);
        let status = item["status"].as_str().unwrap_or("unknown");
        let state = match status {
            "running" => ResourceState::Running,
            "stopped" => ResourceState::Stopped,
            "paused" => ResourceState::Paused,
            _ => ResourceState::Unknown,
        };
        let name = item["name"]
            .as_str()
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                format!(
                    "{}-{}",
                    if resource_type == "lxc" { "lxc" } else { "vm" },
                    vmid.unwrap_or(0)
                )
            });
        let cpu_percent = item["cpu"]
            .as_f64()
            .map(|cpu| ((cpu * 100.0).clamp(0.0, 100.0)) as f32);
        let kind = if resource_type == "lxc" { "lxc" } else { "vm" };
        resources.push(VirtualResource {
            id: provider_id.replace('/', "-"),
            name,
            kind: kind.to_owned(),
            state,
            status: Some(status.to_owned()),
            cpu_percent,
            memory_used_bytes: item["mem"].as_u64(),
            memory_total_bytes: item["maxmem"].as_u64(),
            disk_used_bytes: item["disk"].as_u64(),
            disk_total_bytes: item["maxdisk"].as_u64(),
            uptime_seconds: item["uptime"].as_u64(),
            node,
            image: None,
            vmid,
            ports: Vec::new(),
        });
    }
    resources.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(VirtualizationSnapshot {
        provider: "proxmox".to_owned(),
        provider_version: version,
        info,
        resources,
    })
}

async fn collect_proxmox_info(version_value: Option<&Value>) -> Vec<VirtualizationInfoField> {
    let mut fields = Vec::new();
    if let Some(value) = version_value {
        if let Some(version) = value["version"].as_str().filter(|v| !v.is_empty()) {
            push_info(&mut fields, "Manager version", version);
        }
        if let Some(release) = value["release"].as_str().filter(|v| !v.is_empty()) {
            push_info(&mut fields, "Release", release);
        }
        if let Some(repoid) = value["repoid"].as_str().filter(|v| !v.is_empty()) {
            push_info(&mut fields, "Repository", repoid);
        }
    }
    if let Ok(status) =
        run_proxmox_command(&["get", "/cluster/status", "--output-format", "json"]).await
    {
        if let Some(items) = status.as_array() {
            let mut cluster_name = None;
            let mut nodes = Vec::new();
            for item in items {
                match item["type"].as_str() {
                    Some("cluster") => {
                        cluster_name = item["name"].as_str().map(str::to_owned);
                    }
                    Some("node") => {
                        if let Some(name) = item["name"].as_str() {
                            nodes.push(name.to_owned());
                        }
                    }
                    _ => {}
                }
            }
            if let Some(cluster) = cluster_name.filter(|name| !name.is_empty()) {
                push_info(&mut fields, "Cluster", &cluster);
            }
            if !nodes.is_empty() {
                push_info(&mut fields, "Nodes", &nodes.join(", "));
            }
        }
    }
    fields
}

static LXC_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn lxc_temp_path(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let counter = LXC_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "managez-lxc-{label}-{}-{nanos}-{counter}",
        std::process::id()
    ))
}

async fn run_lxc_script(
    vmid: u32,
    script: &str,
    args: &[&str],
) -> Result<(bool, Vec<u8>, String), String> {
    let mut command = Command::new("pct");
    command
        .arg("exec")
        .arg(vmid.to_string())
        .arg("--")
        .arg("sh")
        .arg("-c")
        .arg(script)
        .arg("sh")
        .args(args)
        .stdin(std::process::Stdio::null());
    let output = tokio::time::timeout(Duration::from_secs(30), command.output())
        .await
        .map_err(|_| "Proxmox LXC command timed out".to_owned())?
        .map_err(|err| err.to_string())?;
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Ok((output.status.success(), output.stdout, stderr))
}

async fn run_pct(args: &[String]) -> Result<(bool, String), String> {
    let mut command = Command::new("pct");
    command.args(args).stdin(std::process::Stdio::null());
    let output = tokio::time::timeout(Duration::from_secs(30), command.output())
        .await
        .map_err(|_| "Proxmox LXC command timed out".to_owned())?
        .map_err(|err| err.to_string())?;
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Ok((output.status.success(), stderr))
}

fn lxc_error(stderr: String, fallback: &str) -> String {
    if stderr.is_empty() {
        fallback.to_owned()
    } else {
        stderr
    }
}

pub(super) async fn lxc_file_list(vmid: u32, path: &str) -> Result<Vec<FileEntry>, String> {
    let script = r#"cd -- "$1" 2>/dev/null || { echo 'path not found' >&2; exit 1; }
for f in * .[!.]* ..?*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  if [ -d "$f" ] && [ ! -L "$f" ]; then t=d; else t=f; fi
  s=0
  if [ -f "$f" ]; then s=$(wc -c < "$f" 2>/dev/null || echo 0); fi
  m=$(date -r "$f" +%s 2>/dev/null || echo 0)
  printf '%s\t%s\t%s\t%s\n' "$t" "$s" "$m" "$f"
done"#;
    let (ok, stdout, stderr) = run_lxc_script(vmid, script, &[path]).await?;
    if !ok {
        return Err(lxc_error(
            stderr,
            &format!("could not list LXC path: {path}"),
        ));
    }
    let output = String::from_utf8_lossy(&stdout);
    let mut entries = Vec::new();
    for line in output.lines() {
        let mut parts = line.splitn(4, '\t');
        let kind = parts.next().unwrap_or("f");
        let size = parts
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        let modified = parts
            .next()
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|value| *value > 0);
        let Some(name) = parts.next() else { continue };
        if name.is_empty() {
            continue;
        }
        entries.push(FileEntry {
            name: name.to_owned(),
            path: join_container_path(path, name),
            is_dir: kind == "d",
            size,
            modified,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

pub(super) async fn lxc_file_read(vmid: u32, path: &str) -> Result<Vec<u8>, String> {
    let script = r#"if [ ! -e "$1" ] && [ ! -L "$1" ]; then echo 'file not found' >&2; exit 1; fi
if [ -d "$1" ]; then echo 'path is a directory' >&2; exit 1; fi
s=$(wc -c < "$1" 2>/dev/null || echo 0)
if [ "$s" -gt 4194304 ]; then echo 'file is too large to open in the editor (max 4 MB)' >&2; exit 1; fi"#;
    let (ok, _, stderr) = run_lxc_script(vmid, script, &[path]).await?;
    if !ok {
        return Err(lxc_error(stderr, "could not read LXC file"));
    }
    let temp = lxc_temp_path("read");
    let temp_string = temp.to_string_lossy().into_owned();
    let result = run_pct(&[
        "pull".to_owned(),
        vmid.to_string(),
        path.to_owned(),
        temp_string,
    ])
    .await;
    let (ok, stderr) = match result {
        Ok(value) => value,
        Err(err) => {
            let _ = std::fs::remove_file(&temp);
            return Err(err);
        }
    };
    if !ok {
        let _ = std::fs::remove_file(&temp);
        return Err(lxc_error(stderr, "could not read LXC file"));
    }
    let data = std::fs::read(&temp).map_err(|err| err.to_string());
    let _ = std::fs::remove_file(&temp);
    let data = data?;
    if data.len() > 4 * 1024 * 1024 {
        return Err("file is too large to open in the editor (max 4 MB)".to_owned());
    }
    Ok(data)
}

pub(super) async fn lxc_file_write(vmid: u32, path: &str, data: &[u8]) -> Result<(), String> {
    if path.trim().is_empty() || path.trim() == "/" {
        return Err("invalid path".to_owned());
    }
    let temp = lxc_temp_path("write");
    std::fs::write(&temp, data).map_err(|err| err.to_string())?;
    let temp_string = temp.to_string_lossy().into_owned();
    let result = run_pct(&[
        "push".to_owned(),
        vmid.to_string(),
        temp_string,
        path.to_owned(),
    ])
    .await;
    let _ = std::fs::remove_file(&temp);
    let (ok, stderr) = result?;
    if !ok {
        return Err(lxc_error(stderr, "could not write LXC file"));
    }
    Ok(())
}

pub(super) async fn lxc_file_create(vmid: u32, path: &str, directory: bool) -> Result<(), String> {
    if directory {
        let script = r#"if [ -e "$1" ] || [ -L "$1" ]; then echo 'path already exists' >&2; exit 1; fi
mkdir -p -- "$1""#;
        let (ok, _, stderr) = run_lxc_script(vmid, script, &[path]).await?;
        if !ok {
            return Err(lxc_error(stderr, "could not create directory"));
        }
        return Ok(());
    }
    let script =
        r#"if [ -e "$1" ] || [ -L "$1" ]; then echo 'path already exists' >&2; exit 1; fi"#;
    let (ok, _, stderr) = run_lxc_script(vmid, script, &[path]).await?;
    if !ok {
        return Err(lxc_error(stderr, "path already exists"));
    }
    lxc_file_write(vmid, path, b"").await
}

pub(super) async fn lxc_file_delete(vmid: u32, path: &str) -> Result<(), String> {
    if path.trim().is_empty() || path.trim() == "/" {
        return Err("refusing to delete the root directory".to_owned());
    }
    let script = r#"if [ ! -e "$1" ] && [ ! -L "$1" ]; then echo 'path does not exist' >&2; exit 1; fi
rm -rf -- "$1""#;
    let (ok, _, stderr) = run_lxc_script(vmid, script, &[path]).await?;
    if !ok {
        return Err(lxc_error(stderr, "could not delete path"));
    }
    Ok(())
}

pub(super) async fn lxc_file_transfer(
    vmid: u32,
    from_path: &str,
    to_path: &str,
    copy: bool,
) -> Result<(), String> {
    if copy {
        let from = join_container_path("/", from_path.trim_start_matches('/'));
        let to = join_container_path("/", to_path.trim_start_matches('/'));
        if to.starts_with(&format!("{from}/")) {
            return Err("cannot copy a path into itself".to_owned());
        }
    }
    let script = if copy {
        r#"if [ ! -e "$1" ] && [ ! -L "$1" ]; then echo 'source does not exist' >&2; exit 1; fi
cp -a -- "$1" "$2""#
    } else {
        r#"if [ ! -e "$1" ] && [ ! -L "$1" ]; then echo 'source does not exist' >&2; exit 1; fi
mv -- "$1" "$2""#
    };
    let (ok, _, stderr) = run_lxc_script(vmid, script, &[from_path, to_path]).await?;
    if !ok {
        return Err(lxc_error(stderr, "could not transfer path"));
    }
    Ok(())
}

pub(super) async fn run_proxmox_command(args: &[&str]) -> Result<Value, String> {
    let output = tokio::time::timeout(
        Duration::from_secs(15),
        Command::new("pvesh").args(args).output(),
    )
    .await
    .map_err(|_| "pvesh timed out".to_owned())?
    .map_err(|err| err.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("pvesh failed: {}", stderr.trim()));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(trimmed).map_err(|err| format!("invalid pvesh JSON: {err}"))
}

pub(super) async fn perform_proxmox_action(
    resource: &VirtualResource,
    action: ResourceAction,
) -> Result<(), String> {
    let (resource_type, vmid) = parse_proxmox_resource(resource)?;
    let node = resource
        .node
        .as_deref()
        .ok_or_else(|| "Proxmox resource is missing its node".to_owned())?;
    let verb = match action {
        ResourceAction::Start => "start",
        ResourceAction::Stop => "stop",
        ResourceAction::Restart => "reboot",
    };
    let path = format!("/nodes/{node}/{resource_type}/{vmid}/status/{verb}");
    let output = tokio::time::timeout(
        Duration::from_secs(60),
        Command::new("pvesh").args(["set", &path]).output(),
    )
    .await
    .map_err(|_| "pvesh timed out".to_owned())?
    .map_err(|err| err.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!("pvesh failed: {}", stderr.trim()))
    }
}
