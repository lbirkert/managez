use std::path::Path;

use anyhow::{Context, Result};
use mangez_core::AgentMetrics;
use sysinfo::{Disks, System};

/// APFS exposes the system/data/preboot/VM volumes as separate mounts under
/// `/System/Volumes`, all backed by the same physical container. Counting
/// them alongside `/` multiplies the reported disk size (e.g. ~1.8 TB on a
/// 1 TB Mac).
pub(crate) fn is_internal_apfs_mount(mount_point: &Path, file_system: &str) -> bool {
    file_system.eq_ignore_ascii_case("apfs") && mount_point.starts_with("/System/Volumes")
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
        for disk in &self.disks {
            let file_system = disk.file_system().to_string_lossy();
            if is_internal_apfs_mount(disk.mount_point(), &file_system) {
                continue;
            }
            disk_total_bytes = disk_total_bytes.saturating_add(disk.total_space());
            disk_available_bytes = disk_available_bytes.saturating_add(disk.available_space());
        }

        AgentMetrics {
            cpu_percent: self.system.global_cpu_usage(),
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
