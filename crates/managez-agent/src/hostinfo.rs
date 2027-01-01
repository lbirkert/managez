//! Static host hardware and operating-system information.
//!
//! The agent collects this once per connection. The values are intentionally
//! best-effort: platforms expose different levels of detail, and the UI simply
//! hides fields that could not be determined.

use std::collections::HashMap;
use std::process::Command;

use managez_core::{HostInfo, NetworkDevice, NetworkService, StorageDevice};
#[cfg(target_os = "macos")]
use serde_json::Value;
use sysinfo::{DiskKind, Disks, System};

/// Collect static information about the local machine.
pub fn collect() -> HostInfo {
    let mut info = HostInfo::default();

    let Ok(mut system) = System::new() else {
        return info;
    };
    system.refresh_cpu_usage();
    system.refresh_memory();

    info.os_name = System::long_os_version()
        .ok()
        .filter(|value| !value.trim().is_empty());
    info.os_version = System::os_version()
        .ok()
        .filter(|value| !value.trim().is_empty());
    info.kernel_version = System::kernel_version()
        .ok()
        .filter(|value| !value.trim().is_empty());
    info.cpu_logical_cores = Some(system.cpus().len() as u32).filter(|count| *count > 0);
    info.cpu_physical_cores = System::physical_core_count()
        .ok()
        .and_then(|count| u32::try_from(count).ok());
    info.memory_total_bytes = Some(system.total_memory()).filter(|total| *total > 0);
    info.cpu_model = system
        .cpus()
        .iter()
        .map(|cpu| cpu.brand().trim())
        .find(|brand| !brand.is_empty())
        .map(str::to_owned);

    #[cfg(target_os = "macos")]
    collect_macos(&mut info);

    #[cfg(target_os = "linux")]
    collect_linux(&mut info);

    if info.storage_devices.is_empty() {
        info.storage_devices = collect_sysinfo_disks();
    }
    if info.storage_devices.len() > 24 {
        info.storage_devices.truncate(24);
    }
    info
}

/// Collect network interfaces and listening services for the local host.
pub fn collect_network() -> (Vec<NetworkDevice>, Vec<NetworkService>) {
    let devices = collect_network_devices();
    let mut services = collect_network_services();
    services.retain(|service| !is_docker_proxy_process(&service.name));
    services.sort_by(|a, b| {
        a.port
            .cmp(&b.port)
            .then_with(|| a.protocol.cmp(&b.protocol))
            .then_with(|| a.address.cmp(&b.address))
            .then_with(|| a.name.cmp(&b.name))
    });
    services.dedup_by(|a, b| {
        a.name == b.name && a.protocol == b.protocol && a.address == b.address && a.port == b.port
    });
    services.truncate(128);
    (devices, services)
}

fn collect_network_devices() -> Vec<NetworkDevice> {
    let Ok(networks) = sysinfo::Networks::new_with_refreshed_list() else {
        return Vec::new();
    };
    let mut devices = Vec::new();
    for (name, network) in &networks {
        let name = name.to_string_lossy().trim().to_owned();
        if name.is_empty() {
            continue;
        }
        let mac = network.mac_address();
        let mac_address = (!mac.is_unspecified()).then(|| mac.to_string());
        let mut addresses: Vec<String> = network
            .ip_networks()
            .iter()
            .map(ToString::to_string)
            .collect();
        addresses.sort();
        addresses.dedup();
        addresses.truncate(8);
        let mtu = Some(network.mtu()).filter(|mtu| *mtu > 0);
        devices.push(NetworkDevice {
            name,
            mac_address,
            addresses,
            mtu,
        });
    }
    devices.sort_by(|a, b| a.name.cmp(&b.name));
    devices.truncate(32);
    devices
}

fn is_docker_proxy_process(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("docker-proxy") || lower == "com.docker.backend" || lower.contains("vpnkit")
}

#[cfg(target_os = "linux")]
fn collect_network_services() -> Vec<NetworkService> {
    use std::collections::HashSet;

    let tables = [
        ("/proc/net/tcp", "tcp", true, false),
        ("/proc/net/tcp6", "tcp", true, true),
        ("/proc/net/udp", "udp", false, false),
        ("/proc/net/udp6", "udp", false, true),
    ];
    let mut raw = Vec::new();
    for (path, protocol, is_tcp, ipv6) in tables {
        if let Ok(content) = std::fs::read_to_string(path) {
            raw.extend(parse_proc_net_table(&content, protocol, is_tcp, ipv6));
        }
    }
    let inodes: HashSet<String> = raw.iter().filter_map(|item| item.inode.clone()).collect();
    let processes = socket_process_names(&inodes);
    raw.into_iter()
        .map(|item| NetworkService {
            name: item
                .inode
                .as_deref()
                .and_then(|inode| processes.get(inode))
                .cloned()
                .unwrap_or_else(|| "host".to_owned()),
            source: "host".to_owned(),
            protocol: item.protocol,
            address: item.address,
            port: item.port,
            target: None,
        })
        .collect()
}

#[cfg(target_os = "linux")]
struct ProcSocket {
    protocol: String,
    address: String,
    port: u16,
    inode: Option<String>,
}

#[cfg(target_os = "linux")]
fn parse_proc_net_table(
    content: &str,
    protocol: &str,
    is_tcp: bool,
    ipv6: bool,
) -> Vec<ProcSocket> {
    let mut sockets = Vec::new();
    for line in content.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 {
            continue;
        }
        if is_tcp && fields[3] != "0A" {
            continue;
        }
        if !is_tcp && fields[3] != "07" {
            continue;
        }
        let Some((address, port)) = parse_proc_address(fields[1], ipv6) else {
            continue;
        };
        if port == 0 {
            continue;
        }
        let inode = fields
            .get(9)
            .map(|value| value.to_string())
            .filter(|value| !value.is_empty() && value != "0");
        sockets.push(ProcSocket {
            protocol: protocol.to_owned(),
            address,
            port,
            inode,
        });
    }
    sockets
}

#[cfg(target_os = "linux")]
fn parse_proc_address(raw: &str, ipv6: bool) -> Option<(String, u16)> {
    let (address_hex, port_hex) = raw.split_once(':')?;
    let port = u16::from_str_radix(port_hex, 16).ok()?;
    if ipv6 {
        if address_hex.len() != 32 {
            return None;
        }
        let mut bytes = [0u8; 16];
        for (index, chunk) in address_hex.as_bytes().chunks(8).enumerate() {
            let part = std::str::from_utf8(chunk).ok()?;
            let value = u32::from_str_radix(part, 16).ok()?;
            bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        Some((std::net::Ipv6Addr::from(bytes).to_string(), port))
    } else {
        if address_hex.len() != 8 {
            return None;
        }
        let value = u32::from_str_radix(address_hex, 16).ok()?;
        let addr = std::net::Ipv4Addr::from(value.swap_bytes());
        Some((addr.to_string(), port))
    }
}

#[cfg(target_os = "linux")]
fn socket_process_names(inodes: &std::collections::HashSet<String>) -> HashMap<String, String> {
    let mut remaining = inodes.clone();
    let mut found = HashMap::new();
    if remaining.is_empty() {
        return found;
    }
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return found;
    };
    let mut pids: Vec<u32> = entries
        .filter_map(|entry| {
            entry
                .ok()?
                .file_name()
                .to_string_lossy()
                .parse::<u32>()
                .ok()
        })
        .collect();
    pids.sort_unstable();
    for pid in pids {
        if remaining.is_empty() {
            break;
        }
        let comm = std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .map(|name| name.trim().to_owned())
            .unwrap_or_default();
        let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(target) = std::fs::read_link(fd.path()) else {
                continue;
            };
            let target = target.to_string_lossy();
            if let Some(inode) = target
                .strip_prefix("socket:[")
                .and_then(|value| value.strip_suffix(']'))
            {
                if remaining.remove(inode) {
                    found.insert(
                        inode.to_owned(),
                        if comm.is_empty() {
                            "host".to_owned()
                        } else {
                            comm.clone()
                        },
                    );
                    if remaining.is_empty() {
                        break;
                    }
                }
            }
        }
    }
    found
}

#[cfg(target_os = "macos")]
fn collect_network_services() -> Vec<NetworkService> {
    let mut services = Vec::new();
    for (args, protocol) in [
        (&["-nP", "-iTCP", "-sTCP:LISTEN", "-Fpcn"][..], "tcp"),
        (&["-nP", "-iUDP", "-Fpcn"][..], "udp"),
    ] {
        let Ok(output) = Command::new("lsof").args(args).output() else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut process_name = String::new();
        for line in text.lines() {
            match line.chars().next() {
                Some('c') => process_name = line[1..].trim().to_owned(),
                Some('n') => {
                    let raw = line[1..].trim();
                    if raw.contains("->") {
                        continue;
                    }
                    if let Some((address, port)) = parse_host_port(raw) {
                        if port == 0 {
                            continue;
                        }
                        services.push(NetworkService {
                            name: if process_name.is_empty() {
                                "host".to_owned()
                            } else {
                                process_name.clone()
                            },
                            source: "host".to_owned(),
                            protocol: protocol.to_owned(),
                            address,
                            port,
                            target: None,
                        });
                    }
                }
                _ => {}
            }
        }
    }
    services
}

#[cfg(target_os = "windows")]
fn collect_network_services() -> Vec<NetworkService> {
    let mut services = Vec::new();
    for (args, protocol) in [
        (&["-ano", "-p", "tcp"][..], "tcp"),
        (&["-ano", "-p", "udp"][..], "udp"),
    ] {
        let Ok(output) = Command::new("netstat").args(args).output() else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.is_empty() {
                continue;
            }
            let line_protocol = fields[0].to_ascii_lowercase();
            if line_protocol != protocol {
                continue;
            }
            if protocol == "tcp" && fields.get(3).copied() != Some("LISTENING") {
                continue;
            }
            let Some(local) = fields.get(1) else {
                continue;
            };
            let Some((address, port)) = parse_host_port(local) else {
                continue;
            };
            if port == 0 {
                continue;
            }
            services.push(NetworkService {
                name: "host".to_owned(),
                source: "host".to_owned(),
                protocol: protocol.to_owned(),
                address,
                port,
                target: None,
            });
        }
    }
    services
}

#[cfg(any(target_os = "macos", target_os = "windows", test))]
fn parse_host_port(raw: &str) -> Option<(String, u16)> {
    let raw = raw.trim();
    let (host, port) = if let Some(rest) = raw.strip_prefix('[') {
        let (host, port) = rest.split_once("]:")?;
        (host, port)
    } else {
        let (host, port) = raw.rsplit_once(':')?;
        (host, port)
    };
    let port = port.parse::<u16>().ok()?;
    let address = match host {
        "*" | "" => "0.0.0.0".to_owned(),
        other => other.to_owned(),
    };
    Some((address, port))
}

fn collect_sysinfo_disks() -> Vec<StorageDevice> {
    let Ok(disks) = Disks::new_with_refreshed_list() else {
        return Vec::new();
    };
    let mut devices = Vec::new();
    for disk in &disks {
        let file_system = disk.file_system().to_string_lossy().to_string();
        if crate::metrics::should_skip_disk(disk.mount_point(), &file_system) {
            continue;
        }
        let name = disk.name().to_string_lossy().to_string();
        let mount_point = disk.mount_point().to_string_lossy().to_string();
        let kind = match disk.kind() {
            DiskKind::HDD => Some("hdd".to_owned()),
            DiskKind::SSD => Some("ssd".to_owned()),
            DiskKind::Unknown(_) => None,
        };
        if name.is_empty() && mount_point.is_empty() {
            continue;
        }
        devices.push(StorageDevice {
            name: if name.is_empty() {
                mount_point.clone()
            } else {
                name
            },
            model: None,
            kind,
            size_bytes: Some(disk.total_space()).filter(|size| *size > 0),
            mount_point: (!mount_point.is_empty()).then_some(mount_point),
            file_system: (!file_system.is_empty()).then_some(file_system),
        });
    }
    devices
}

#[cfg(target_os = "macos")]
fn collect_macos(info: &mut HostInfo) {
    let output = Command::new("system_profiler")
        .args([
            "SPHardwareDataType",
            "SPMemoryDataType",
            "SPStorageDataType",
            "-json",
        ])
        .output();
    if let Ok(output) = output {
        if output.status.success() {
            if let Ok(value) = serde_json::from_slice::<Value>(&output.stdout) {
                apply_macos_profiler(info, &value);
            }
        }
    }
    if info.memory_type.is_none()
        && info
            .cpu_model
            .as_deref()
            .map(|cpu| cpu.starts_with("Apple "))
            .unwrap_or(false)
    {
        info.memory_type = Some("Unified Memory".to_owned());
    }
    if info.machine_model.is_none() && info.cpu_model.is_some() {
        info.machine_model = info.os_name.clone();
    }
}

#[cfg(target_os = "macos")]
fn apply_macos_profiler(info: &mut HostInfo, value: &Value) {
    if let Some(hardware) = value["SPHardwareDataType"]
        .as_array()
        .and_then(|items| items.first())
    {
        let machine_name = string_field(hardware, &["machine_name"]);
        let model_identifier = string_field(hardware, &["machine_model", "model_identifier"]);
        info.machine_model = match (machine_name, model_identifier) {
            (Some(name), Some(model)) if !name.eq_ignore_ascii_case(&model) => {
                Some(format!("{name} ({model})"))
            }
            (Some(name), _) => Some(name),
            (None, Some(model)) => Some(model),
            _ => info.machine_model.take(),
        };
        if let Some(chip) = string_field(hardware, &["chip_type", "processor_name"]) {
            info.cpu_model = Some(chip);
        }
        if let Some(cores) = hardware["number_cores"]
            .as_u64()
            .or_else(|| hardware["number_processors"].as_u64())
            .and_then(|value| u32::try_from(value).ok())
        {
            info.cpu_physical_cores = Some(cores);
        }
        if let Some(memory) = string_field(hardware, &["physical_memory", "memory"]) {
            if let Some(bytes) = parse_size_string(&memory) {
                info.memory_total_bytes = Some(bytes);
            }
        }
    }

    if let Some(memory_items) = value["SPMemoryDataType"].as_array() {
        for item in memory_items {
            if info.memory_type.is_none() {
                if let Some(raw) = find_key_string(item, &["dimm_type", "memory_type"]) {
                    let cleaned = raw.trim();
                    if !cleaned.is_empty() && !cleaned.eq_ignore_ascii_case("unknown") {
                        info.memory_type = Some(cleaned.to_owned());
                    }
                }
            }
            if info.memory_speed_mhz.is_none() {
                if let Some(raw) = find_key_string(item, &["dimm_speed", "memory_speed", "speed"]) {
                    info.memory_speed_mhz = parse_mhz(&raw);
                }
            }
        }
    }

    let mut devices: Vec<StorageDevice> = Vec::new();
    if let Some(storage_items) = value["SPStorageDataType"].as_array() {
        for item in storage_items {
            let physical = item.get("physical_drive").unwrap_or(item);
            let model = string_field(physical, &["device_name", "model"]);
            let bsd_name =
                string_field(item, &["bsd_name"]).or_else(|| string_field(item, &["device_name"]));
            let name = bsd_name
                .clone()
                .or_else(|| model.clone())
                .or_else(|| string_field(item, &["_name"]))
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let dedup_key = model.clone().unwrap_or_else(|| name.clone());
            if devices.iter().any(|existing| {
                existing.model.as_deref().unwrap_or(&existing.name) == dedup_key
                    || existing.name == name
            }) {
                continue;
            }
            let size_bytes = physical["size_in_bytes"]
                .as_u64()
                .or_else(|| item["size_in_bytes"].as_u64())
                .or_else(|| {
                    string_field(item, &["size"])
                        .and_then(|raw| parse_size_string(raw.trim_start_matches("Capacity: ")))
                });
            let kind = string_field(physical, &["medium_type"])
                .map(|raw| normalize_storage_kind(&raw))
                .or_else(|| Some("volume".to_owned()));
            devices.push(StorageDevice {
                name,
                model,
                kind,
                size_bytes,
                mount_point: string_field(item, &["mount_point"]),
                file_system: string_field(item, &["file_system_type"]),
            });
        }
    }
    if !devices.is_empty() {
        info.storage_devices = devices;
    }
}

#[cfg(target_os = "macos")]
fn find_key_string(value: &Value, keys: &[&str]) -> Option<String> {
    match value {
        Value::Object(map) => {
            for key in keys {
                if let Some(found) = map.get(*key).and_then(Value::as_str) {
                    let cleaned = found.trim();
                    if !cleaned.is_empty() {
                        return Some(cleaned.to_owned());
                    }
                }
            }
            for child in map.values() {
                if let Some(found) = find_key_string(child, keys) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(items) => items.iter().find_map(|item| find_key_string(item, keys)),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn string_field(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        value
            .get(*key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|raw| !raw.is_empty())
            .map(str::to_owned)
    })
}

#[cfg(target_os = "macos")]
fn normalize_storage_kind(raw: &str) -> String {
    let lower = raw.to_lowercase();
    if lower.contains("solid") || lower.contains("ssd") {
        "ssd".to_owned()
    } else if lower.contains("rotational") || lower.contains("hdd") || lower.contains("hard") {
        "hdd".to_owned()
    } else if lower.contains("nvme") {
        "nvme".to_owned()
    } else {
        raw.trim().to_owned()
    }
}

#[cfg(target_os = "macos")]
fn parse_mhz(raw: &str) -> Option<u32> {
    let number = raw
        .split_whitespace()
        .find_map(|part| part.parse::<u32>().ok())?;
    Some(number)
}

#[cfg(any(target_os = "macos", test))]
fn parse_size_string(raw: &str) -> Option<u64> {
    let cleaned = raw.trim();
    if cleaned.is_empty() {
        return None;
    }
    let split = cleaned
        .find(|ch: char| !ch.is_ascii_digit() && ch != '.' && ch != ',')
        .unwrap_or(cleaned.len());
    let number = cleaned[..split].replace(',', "").parse::<f64>().ok()?;
    let unit = cleaned[split..].trim().to_lowercase();
    let multiplier = if unit.starts_with("tb") || unit.starts_with('t') {
        1024f64.powi(4)
    } else if unit.starts_with("gb") || unit.starts_with('g') {
        1024f64.powi(3)
    } else if unit.starts_with("mb") || unit.starts_with('m') {
        1024f64.powi(2)
    } else if unit.starts_with("kb") || unit.starts_with('k') {
        1024f64
    } else {
        1.0
    };
    Some((number * multiplier) as u64)
}

#[cfg(target_os = "linux")]
fn collect_linux(info: &mut HostInfo) {
    if let Ok(content) = std::fs::read_to_string("/etc/os-release") {
        apply_os_release(info, &content);
    }

    let vendor = read_trimmed("/sys/devices/virtual/dmi/id/sys_vendor");
    let product = read_trimmed("/sys/devices/virtual/dmi/id/product_name");
    info.machine_model = match (vendor, product) {
        (Some(vendor), Some(product)) => Some(format!("{vendor} {product}")),
        (None, Some(product)) => Some(product),
        (Some(vendor), None) => Some(vendor),
        _ => info.machine_model.take(),
    };

    if let Ok(output) = Command::new("dmidecode").args(["-t", "memory"]).output() {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            let (memory_type, speed) = parse_dmidecode_memory(&text);
            if info.memory_type.is_none() {
                info.memory_type = memory_type;
            }
            if info.memory_speed_mhz.is_none() {
                info.memory_speed_mhz = speed;
            }
        }
    }

    let devices = collect_linux_block_devices();
    if !devices.is_empty() {
        info.storage_devices = devices;
    }
}

#[cfg(target_os = "linux")]
fn read_trimmed(path: &str) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

#[cfg(target_os = "linux")]
fn apply_os_release(info: &mut HostInfo, content: &str) {
    let mut name = None;
    let mut version = None;
    for line in content.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').trim_matches('\'').to_owned();
        match key {
            "NAME" => name = Some(value),
            "VERSION" => version = Some(value),
            "VERSION_ID" if version.is_none() => version = Some(value),
            _ => {}
        }
    }
    if name.is_some() {
        info.os_name = name;
    }
    if version.is_some() {
        info.os_version = version;
    }
}

#[cfg(target_os = "linux")]
fn parse_dmidecode_memory(text: &str) -> (Option<String>, Option<u32>) {
    let mut memory_type = None;
    let mut speed = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if key == "Type"
            && memory_type.is_none()
            && !value.is_empty()
            && !value.eq_ignore_ascii_case("unknown")
            && !value.eq_ignore_ascii_case("other")
        {
            memory_type = Some(value.to_owned());
        }
        if key == "Configured Memory Speed" || key == "Speed" {
            if speed.is_none() && !value.is_empty() && !value.eq_ignore_ascii_case("unknown") {
                speed = value
                    .split_whitespace()
                    .next()
                    .and_then(|part| part.parse::<u32>().ok());
            }
        }
    }
    (memory_type, speed)
}

#[cfg(target_os = "linux")]
fn collect_linux_block_devices() -> Vec<StorageDevice> {
    let Ok(entries) = std::fs::read_dir("/sys/block") else {
        return Vec::new();
    };
    let mut devices = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("loop")
            || name.starts_with("ram")
            || name.starts_with("zram")
            || name.starts_with("dm-")
            || name.starts_with("md")
        {
            continue;
        }
        let base = entry.path();
        let size_sectors = std::fs::read_to_string(base.join("size"))
            .ok()
            .and_then(|raw| raw.trim().parse::<u64>().ok());
        let size_bytes = size_sectors.and_then(|sectors| sectors.checked_mul(512));
        if size_bytes.unwrap_or(0) == 0 {
            continue;
        }
        let model = read_trimmed(&base.join("device/model").to_string_lossy())
            .or_else(|| read_trimmed(&base.join("device/name").to_string_lossy()));
        let rotational = read_trimmed(&base.join("queue/rotational").to_string_lossy());
        let kind = if name.starts_with("nvme") {
            Some("nvme".to_owned())
        } else {
            match rotational.as_deref() {
                Some("0") => Some("ssd".to_owned()),
                Some("1") => Some("hdd".to_owned()),
                _ => None,
            }
        };
        devices.push(StorageDevice {
            name,
            model,
            kind,
            size_bytes,
            mount_point: None,
            file_system: None,
        });
    }
    devices.sort_by(|a, b| a.name.cmp(&b.name));
    devices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_size_strings() {
        assert_eq!(parse_size_string("16 GB"), Some(16 * 1024 * 1024 * 1024));
        assert_eq!(parse_size_string("512 MB"), Some(512 * 1024 * 1024));
        assert_eq!(
            parse_size_string("1.5 TB"),
            Some((1.5 * 1024.0 * 1024.0 * 1024.0 * 1024.0) as u64)
        );
    }

    #[test]
    fn parses_dmidecode_memory() {
        let sample = "Memory Device\n\tSize: 16 GB\n\tType: DDR5\n\tSpeed: 5600 MT/s\n";
        assert_eq!(
            parse_dmidecode_memory(sample),
            (Some("DDR5".to_owned()), Some(5600))
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_os_release() {
        let mut info = HostInfo::default();
        apply_os_release(
            &mut info,
            "NAME=\"Ubuntu\"\nVERSION=\"24.04.1 LTS (Noble Numbat)\"\nVERSION_ID=\"24.04\"\n",
        );
        assert_eq!(info.os_name.as_deref(), Some("Ubuntu"));
        assert_eq!(
            info.os_version.as_deref(),
            Some("24.04.1 LTS (Noble Numbat)")
        );
    }

    #[test]
    fn parses_host_port_formats() {
        assert_eq!(
            parse_host_port("127.0.0.1:8080"),
            Some(("127.0.0.1".to_owned(), 8080))
        );
        assert_eq!(parse_host_port("*:443"), Some(("0.0.0.0".to_owned(), 443)));
        assert_eq!(parse_host_port("[::]:53"), Some(("::".to_owned(), 53)));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_proc_net_tables() {
        let tcp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 12345 1 0\n   1: 0100007F:1F91 00000000:0000 01 00000000:00000000 00:00000000 00000000     0        0 999 1 0\n";
        let sockets = parse_proc_net_table(tcp, "tcp", true, false);
        assert_eq!(sockets.len(), 1);
        assert_eq!(sockets[0].address, "127.0.0.1");
        assert_eq!(sockets[0].port, 8080);
        assert_eq!(sockets[0].inode.as_deref(), Some("12345"));
        let udp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 00000000:0035 00000000:0000 07 00000000:00000000 00:00000000 00000000     0        0 777 1 0\n";
        let sockets = parse_proc_net_table(udp, "udp", false, false);
        assert_eq!(sockets.len(), 1);
        assert_eq!(sockets[0].address, "0.0.0.0");
        assert_eq!(sockets[0].port, 53);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn parses_macos_profiler_json() {
        let value: Value = serde_json::from_str(
            r#"{
                "SPHardwareDataType": [{
                    "machine_name": "MacBook Pro",
                    "machine_model": "Mac15,6",
                    "chip_type": "Apple M3 Pro",
                    "number_cores": 12,
                    "physical_memory": "36 GB"
                }],
                "SPMemoryDataType": [{"dimm_type": "LPDDR5", "dimm_speed": "6400 MHz"}],
                "SPStorageDataType": [{
                    "bsd_name": "disk3",
                    "mount_point": "/",
                    "file_system_type": "APFS",
                    "physical_drive": {
                        "device_name": "APPLE SSD AP1024Z",
                        "medium_type": "solid state",
                        "size_in_bytes": 1000555581440
                    }
                }]
            }"#,
        )
        .unwrap();
        let mut info = HostInfo::default();
        apply_macos_profiler(&mut info, &value);
        assert_eq!(info.cpu_model.as_deref(), Some("Apple M3 Pro"));
        assert_eq!(info.memory_type.as_deref(), Some("LPDDR5"));
        assert_eq!(info.memory_speed_mhz, Some(6400));
        assert_eq!(info.storage_devices.len(), 1);
        assert_eq!(info.storage_devices[0].kind.as_deref(), Some("ssd"));
    }
}
