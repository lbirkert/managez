use std::collections::HashSet;
use std::path::Path;

use anyhow::{Context, Result};
use managez_core::AgentMetrics;
use sysinfo::{Disks, System};

/// APFS exposes the system/data/preboot/VM volumes as separate mounts under
/// `/System/Volumes`, all backed by the same physical container. Counting
/// them alongside `/` multiplies the reported disk size (e.g. ~1.8 TB on a
/// 1 TB Mac).
pub(crate) fn is_internal_apfs_mount(mount_point: &Path, file_system: &str) -> bool {
    file_system.eq_ignore_ascii_case("apfs") && mount_point.starts_with("/System/Volumes")
}

/// Filesystems that are virtual, container overlays, or kernel pseudo-filesystems.
/// Counting them duplicates the backing disk or reports nonsensical sizes (for
/// example Docker overlay mounts on a 240 GB host).
fn is_virtual_file_system(file_system: &str) -> bool {
    let fs = file_system.trim().to_ascii_lowercase();
    matches!(
        fs.as_str(),
        "overlay"
            | "aufs"
            | "tmpfs"
            | "devtmpfs"
            | "proc"
            | "sysfs"
            | "cgroup"
            | "cgroup2"
            | "devpts"
            | "debugfs"
            | "tracefs"
            | "securityfs"
            | "pstore"
            | "bpf"
            | "autofs"
            | "mqueue"
            | "hugetlbfs"
            | "configfs"
            | "fusectl"
            | "ramfs"
            | "rpc_pipefs"
            | "nfsd"
            | "nsfs"
            | "squashfs"
            | "efivarfs"
            | "binfmt_misc"
            | "selinuxfs"
            | "fuse.lxcfs"
            | "fuse.gvfsd-fuse"
            | "fuse.portal"
    )
}

/// Decide whether a mounted filesystem should be excluded from host disk totals.
pub(crate) fn should_skip_disk(mount_point: &Path, file_system: &str) -> bool {
    is_internal_apfs_mount(mount_point, file_system) || is_virtual_file_system(file_system)
}

/// Collects CPU, memory and disk usage for the local host.
pub struct MetricsCollector {
    system: System,
    disks: Disks,
}

impl MetricsCollector {
    pub fn new() -> Result<Self> {
        let mut system = System::new().context("failed to initialize system metrics")?;
        system.refresh_cpu_usage();
        system.refresh_memory();
        let disks =
            Disks::new_with_refreshed_list().context("failed to initialize disk metrics")?;
        Ok(Self { system, disks })
    }

    pub async fn collect(&mut self) -> AgentMetrics {
        self.system.refresh_cpu_usage();
        tokio::time::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL).await;
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.disks.refresh(false);

        let memory_total_bytes = self.system.total_memory();
        let memory_used_bytes = self.system.used_memory();

        let mut disk_total_bytes = 0u64;
        let mut disk_available_bytes = 0u64;
        let mut seen_devices = HashSet::new();
        for disk in &self.disks {
            let file_system = disk.file_system().to_string_lossy();
            if should_skip_disk(disk.mount_point(), &file_system) {
                continue;
            }
            // The same block device can be bind-mounted at multiple paths. Only
            // count its capacity once (device ID matches stat.st_dev on Unix).
            if let Some(device_id) = disk.id() {
                if !seen_devices.insert(device_id) {
                    continue;
                }
            }
            disk_total_bytes = disk_total_bytes.saturating_add(disk.total_space());
            disk_available_bytes = disk_available_bytes.saturating_add(disk.available_space());
        }

        // Report aggregate utilization across all logical cores: a fully busy
        // 4-core machine reports 400%, so the dashboard can display
        // `250% / 4 Cores`. Resource-level CPU values use the same convention.
        let cpu_percent = self
            .system
            .cpus()
            .iter()
            .map(|cpu| cpu.usage() as f64)
            .sum::<f64>() as f32;
        AgentMetrics {
            cpu_percent,
            memory_used_bytes,
            memory_total_bytes,
            disk_used_bytes: disk_total_bytes.saturating_sub(disk_available_bytes),
            disk_total_bytes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_virtual_and_container_filesystems() {
        assert!(should_skip_disk(Path::new("/mnt/overlay"), "overlay"));
        assert!(should_skip_disk(Path::new("/run"), "tmpfs"));
        assert!(should_skip_disk(Path::new("/var/lib/lxcfs"), "fuse.lxcfs"));
        assert!(!should_skip_disk(Path::new("/"), "ext4"));
        assert!(!should_skip_disk(Path::new("/data"), "xfs"));
        assert!(!should_skip_disk(Path::new("/mnt/nas"), "nfs4"));
    }

    #[test]
    fn ignores_internal_apfs_volumes() {
        assert!(is_internal_apfs_mount(
            Path::new("/System/Volumes/Data"),
            "apfs"
        ));
        assert!(is_internal_apfs_mount(
            Path::new("/System/Volumes/VM"),
            "apfs"
        ));
        assert!(!is_internal_apfs_mount(Path::new("/"), "apfs"));
        assert!(!is_internal_apfs_mount(
            Path::new("/Volumes/External"),
            "apfs"
        ));
        assert!(!is_internal_apfs_mount(
            Path::new("/System/Volumes/Data"),
            "ext4"
        ));
    }
}
