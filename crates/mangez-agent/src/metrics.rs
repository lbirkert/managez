use anyhow::{Context, Result};
use mangez_core::AgentMetrics;
use sysinfo::{Disks, System};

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
