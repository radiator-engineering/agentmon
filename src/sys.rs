//! System metrics via sysinfo 0.39.6. `SystemMonitor` owns the live `System`
//! and, on each tick, produces a plain `SysView` snapshot so no sysinfo types
//! leak into the render layer. Runs synchronously on the UI tick — it is fast
//! and local. Constructors are infallible in 0.39.6 (no `?`).

use std::cmp::Ordering;

use sysinfo::{
    CpuRefreshKind, MemoryRefreshKind, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System,
};

use crate::util::AgentKind;

/// One process row, normalized for display.
#[derive(Debug, Clone)]
pub struct ProcInfo {
    pub pid: u32,
    /// CPU percent normalized to 0..=100 (sysinfo sums across cores).
    pub cpu: f32,
    /// Resident memory in bytes.
    pub mem: u64,
    /// Memory as a percent of total RAM.
    pub mem_pct: f32,
    pub name: String,
    pub agent: AgentKind,
}

/// A frame-ready snapshot of system state. Owned, cheap to read, no borrows.
#[derive(Debug, Clone, Default)]
pub struct SysView {
    pub global_cpu: f32,
    pub cores: Vec<f32>,
    pub mem_used: u64,
    pub mem_total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub load: (f64, f64, f64),
    pub uptime: u64,
    /// All processes, sorted by CPU descending.
    pub procs: Vec<ProcInfo>,
}

pub struct SystemMonitor {
    sys: System,
}

impl SystemMonitor {
    /// Build a `System` that refreshes only CPU + memory + processes, then
    /// prime the CPU baseline (CPU% is a diff between two samples, so the
    /// first reading is meaningless). The one-time prime sleep is the
    /// documented minimum interval and runs once at startup, before the loop.
    pub fn new() -> Self {
        let refresh = RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::everything())
            .with_memory(MemoryRefreshKind::everything())
            .with_processes(
                ProcessRefreshKind::nothing()
                    .with_cpu()
                    .with_memory()
                    .without_tasks(),
            );
        let mut sys = System::new_with_specifics(refresh);
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        sys.refresh_cpu_all();
        Self { sys }
    }

    /// The host name, cached by the caller (it recomputes on every call).
    pub fn host_name() -> String {
        System::host_name().unwrap_or_else(|| "unknown".to_string())
    }

    /// Refresh exactly what we read and return an owned snapshot.
    pub fn refresh(&mut self) -> SysView {
        self.sys.refresh_cpu_all();
        self.sys.refresh_memory();
        self.sys.refresh_processes(ProcessesToUpdate::All, true);

        let cores: Vec<f32> = self
            .sys
            .cpus()
            .iter()
            .map(sysinfo::Cpu::cpu_usage)
            .collect();
        let core_count = cores.len().max(1) as f32;
        let mem_total = self.sys.total_memory();

        let mut procs: Vec<ProcInfo> = self
            .sys
            .processes()
            .values()
            .map(|p| {
                let name = p.name().to_string_lossy().to_string();
                let mem = p.memory();
                let mem_pct = if mem_total > 0 {
                    (mem as f32 / mem_total as f32) * 100.0
                } else {
                    0.0
                };
                ProcInfo {
                    pid: p.pid().as_u32(),
                    cpu: p.cpu_usage() / core_count,
                    mem,
                    mem_pct,
                    agent: AgentKind::from_name(&name),
                    name,
                }
            })
            .collect();

        // f32 has no total order (NaN); partial_cmp + unwrap_or is the
        // documented, panic-free way to sort floats.
        procs.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(Ordering::Equal));

        let load = System::load_average();
        SysView {
            global_cpu: self.sys.global_cpu_usage(),
            cores,
            mem_used: self.sys.used_memory(),
            mem_total,
            swap_used: self.sys.used_swap(),
            swap_total: self.sys.total_swap(),
            load: (load.one, load.five, load.fifteen),
            uptime: System::uptime(),
            procs,
        }
    }
}
