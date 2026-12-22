#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use std::time::Duration;

use lattice_app_guest::fs;
use lattice_app_guest::sync_state::Node;
use lattice_app_guest::time::{TimeoutError, now_monotonic_ms, now_wall_ms, timeout};
use lattice_app_guest::{AsyncRunner, export_runner_v1_4};
use lattice_stats_common::{
    DiskBackoff, DiskReading, DiskUsage, ProcReadings, RunnerLogic, StatsError, combine_usage,
    parse_disk_groups,
};

const PROC_STAT: &str = "/proc/stat";
const PROC_MEMINFO: &str = "/proc/meminfo";
const PROC_LOADAVG: &str = "/proc/loadavg";
const PROC_MOUNTINFO: &str = "/proc/self/mountinfo";
/// `MX_DISK_READ_TIMEOUT`: longest wait for one disk reading (MX-25).
const DISK_READ_TIMEOUT_MS: u64 = 100;
/// `MX_DISK_BUDGET`: time after which a sample starts no disk reading (MX-25).
const DISK_BUDGET_MS: u64 = 400;

/// The worker stats runner: `lattice:app@1.4.0` adapter over [`RunnerLogic`].
#[derive(Default)]
struct StatsRunner {
    logic: RunnerLogic,
    backoff: DiskBackoff,
}

impl AsyncRunner for StatsRunner {
    type Error = StatsError;

    async fn init(&mut self, _params: &[u8]) -> Result<(), StatsError> {
        self.sample(true).await
    }

    async fn load(&mut self, state: &[u8]) -> Result<(), StatsError> {
        self.logic.load(state)
    }

    async fn intent(&mut self, _method: &str, _payload: &[u8]) -> Result<(), StatsError> {
        Ok(())
    }

    async fn tick(&mut self) -> Result<(), StatsError> {
        self.sample(false).await
    }

    async fn state(&self) -> Node {
        self.logic.state()
    }
}

impl StatsRunner {
    async fn sample(&mut self, init: bool) -> Result<(), StatsError> {
        let stat = fs::read_text(PROC_STAT).await.ok();
        let meminfo = fs::read_text(PROC_MEMINFO).await.ok();
        let loadavg = fs::read_text(PROC_LOADAVG).await.ok();
        let mountinfo = fs::read_text(PROC_MOUNTINFO).await.ok();
        let groups = mountinfo
            .as_deref()
            .map(parse_disk_groups)
            .unwrap_or_default();
        let started = now_monotonic_ms();
        let mounts: Vec<String> = groups
            .iter()
            .flat_map(|group| group.members.iter().cloned())
            .collect();
        self.backoff.begin_sample(&mounts);
        let mut disks: Vec<DiskReading<'_>> = Vec::with_capacity(groups.len());
        for group in &groups {
            let mut members = Vec::with_capacity(group.members.len());
            for mount in &group.members {
                let usage = self.disk_usage(mount, started).await;
                members.push(usage);
                // One missing dataset already makes the pool missing (MX-55),
                // and each further stalled read would hold a host thread.
                if usage.is_none() {
                    break;
                }
            }
            disks.push(DiskReading {
                mount_point: group.mount_point.as_str(),
                usage: combine_usage(&members),
            });
        }
        let readings = ProcReadings {
            stat: stat.as_deref(),
            meminfo: meminfo.as_deref(),
            loadavg: loadavg.as_deref(),
            mountinfo: mountinfo.as_deref(),
            disks: &disks,
        };
        if init {
            self.logic.init(now_wall_ms(), now_monotonic_ms(), readings)
        } else {
            self.logic.tick(now_wall_ms(), now_monotonic_ms(), readings)
        }
    }

    /// Reads one mount unless the budget is spent or it is backing off
    /// (MX-25, MX-53).
    async fn disk_usage(&mut self, mount: &str, started: u64) -> Option<DiskUsage> {
        let spent = now_monotonic_ms().saturating_sub(started) >= DISK_BUDGET_MS;
        if spent || !self.backoff.is_due(mount) {
            return None;
        }
        let deadline = Duration::from_millis(DISK_READ_TIMEOUT_MS);
        let result = timeout(deadline, fs::statvfs(mount)).await;
        if matches!(result, Err(TimeoutError::Elapsed)) {
            self.backoff.timed_out(mount);
        } else {
            self.backoff.completed(mount);
        }
        let usage = result.ok()?.ok()?;
        Some(DiskUsage {
            total: usage.total,
            used: usage.used,
        })
    }
}

export_runner_v1_4!(StatsRunner);
