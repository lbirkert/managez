//! Network interface and listening-service discovery for host pages.

#[cfg(target_os = "linux")]
use std::collections::HashMap;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::process::Command;

use managez_core::{NetworkDevice, NetworkService};

/// Collect network interfaces and listening services for the local host.
pub fn collect() -> (Vec<NetworkDevice>, Vec<NetworkService>) {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
