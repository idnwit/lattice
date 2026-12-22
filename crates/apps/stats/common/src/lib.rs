#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod disk_backoff;
mod error;
mod mounts;
mod proc_parse;
mod runner;
mod viewer;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod viewer_tests;

pub use disk_backoff::DiskBackoff;
pub use error::StatsError;
pub use mounts::{DiskGroup, combine_usage, parse_disk_groups, parse_proc_mountinfo};
pub use proc_parse::{
    CpuCounters, DiskUsage, StatsSummary, compute_cpu_shares, format_bytes_binary,
    parse_proc_loadavg, parse_proc_meminfo, parse_proc_stat, summary_from_state,
};
pub use runner::{DiskReading, ProcReadings, RunnerLogic};
pub use viewer::ViewerLogic;

/// Schema version of the `metrics_history` stream family.
pub const SCHEMA_VERSION: u32 = lattice_metrics::METRICS_SCHEMA_VERSION;

/// Domain type name of the `metrics_history` root node.
pub const METRICS_DOMAIN_TYPE: &str = lattice_metrics::METRICS_DOMAIN_TYPE;

/// Returns the `metrics_history` v1 sync state registry used by `dev.lattice.stats`.
#[must_use]
pub fn stats_registry() -> lattice_sync_state::Registry {
    lattice_metrics::metrics_registry_v1()
}
