use lattice_metrics::{
    Disk, History, MX_INTERVAL_MS, MX_MAX_MOUNTS, Patch, Sample, apply_patch, metrics_registry_v1,
};
use lattice_sync_state::{Node, decode_node};

use crate::error::StatsError;
use crate::mounts::parse_proc_mountinfo;
use crate::proc_parse::{
    CpuCounters, DiskUsage, compute_cpu_shares, parse_proc_loadavg, parse_proc_meminfo,
    parse_proc_stat,
};

/// One per-mount usage reading for a sampling tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct DiskReading<'a> {
    /// Mount-point path this reading belongs to.
    pub mount_point: &'a str,
    /// Filesystem usage, or `None` when the reading is missing.
    pub usage: Option<DiskUsage>,
}

/// Optional raw text readings from Linux `/proc` files for one sampling tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct ProcReadings<'a> {
    /// Contents of `/proc/stat`, if readable.
    pub stat: Option<&'a str>,
    /// Contents of `/proc/meminfo`, if readable.
    pub meminfo: Option<&'a str>,
    /// Contents of `/proc/loadavg`, if readable.
    pub loadavg: Option<&'a str>,
    /// Contents of `/proc/self/mountinfo`, if readable.
    pub mountinfo: Option<&'a str>,
    /// Per-mount `statvfs` readings for this tick.
    pub disks: &'a [DiskReading<'a>],
}

/// Pure runner state machine for `dev.lattice.stats`.
#[derive(Debug, Default)]
pub struct RunnerLogic {
    started_at: Option<u64>,
    first_monotonic_ms: Option<u64>,
    last_tick: Option<u32>,
    prev_cpu: Vec<Option<CpuCounters>>,
    history: Option<History>,
}

impl RunnerLogic {
    /// Creates an uninitialized runner.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Initializes the history with an initial sample at tick `0`.
    ///
    /// Per MX-7, the first sample records `cpu: None` while baselining `prev_cpu`
    /// so the second sample reports live CPU busy shares.
    ///
    /// # Errors
    ///
    /// Returns [`StatsError::Metrics`] if the initial history fails validation.
    pub fn init(
        &mut self,
        wall_ms: u64,
        monotonic_ms: u64,
        readings: ProcReadings<'_>,
    ) -> Result<(), StatsError> {
        let started_at = wall_ms.max(1);
        let curr_cpu = readings.stat.map(parse_proc_stat).unwrap_or_default();
        let (mem, swap) = readings
            .meminfo
            .map(parse_proc_meminfo)
            .unwrap_or((None, None));
        let load = readings.loadavg.and_then(parse_proc_loadavg);
        let (mounts, disks, disks_truncated) = collect_init_disks(&readings);
        let sample = Sample::try_new(0, None, false, mem, swap, disks, disks_truncated, load)?;
        let history = History::try_new(started_at, mounts, vec![sample])?;
        self.started_at = Some(started_at);
        self.first_monotonic_ms = Some(monotonic_ms);
        self.last_tick = Some(0);
        self.prev_cpu = curr_cpu;
        self.history = Some(history);
        Ok(())
    }

    /// Restores committed canonical state bytes.
    ///
    /// Clears `prev_cpu` so the next sample re-baselines CPU counters per MX-7.
    ///
    /// # Errors
    ///
    /// Returns [`StatsError::InvalidState`] when bytes are not a valid canonical
    /// `metrics_history` v1 node.
    pub fn load(&mut self, bytes: &[u8]) -> Result<(), StatsError> {
        let registry = metrics_registry_v1();
        let node = decode_node(bytes, &registry).map_err(|_| StatsError::InvalidState)?;
        let history = History::from_node(&node).map_err(|_| StatsError::InvalidState)?;
        self.started_at = Some(history.started_at());
        self.last_tick = history.samples().last().map(Sample::tick);
        self.first_monotonic_ms = None;
        self.prev_cpu.clear();
        self.history = Some(history);
        Ok(())
    }

    /// Records one sampling tick and evicts samples outside `MX_HISTORY_TICKS`.
    ///
    /// # Errors
    ///
    /// Returns [`StatsError::TickExhausted`] on `u32` overflow or
    /// [`StatsError::Metrics`] if the resulting history fails validation.
    pub fn tick(
        &mut self,
        wall_ms: u64,
        monotonic_ms: u64,
        readings: ProcReadings<'_>,
    ) -> Result<(), StatsError> {
        if self.history.is_none() {
            return self.init(wall_ms, monotonic_ms, readings);
        }
        let next_tick = self.next_tick(monotonic_ms)?;
        let Some(history) = self.history.as_ref() else {
            return self.init(wall_ms, monotonic_ms, readings);
        };
        let curr_cpu = readings.stat.map(parse_proc_stat).unwrap_or_default();
        let (cpu, cpu_truncated) = compute_cpu_shares(&self.prev_cpu, &curr_cpu);
        let (mem, swap) = readings
            .meminfo
            .map(parse_proc_meminfo)
            .unwrap_or((None, None));
        let load = readings.loadavg.and_then(parse_proc_loadavg);
        let (new_mounts, disks, disks_truncated) = collect_tick_disks(history.mounts(), &readings);
        let sample = Sample::try_new(
            next_tick,
            cpu,
            cpu_truncated,
            mem,
            swap,
            disks,
            disks_truncated,
            load,
        )?;
        let patch = Patch::try_new(new_mounts, sample)?;
        let updated = apply_patch(history, &patch)?;
        self.prev_cpu = curr_cpu;
        self.last_tick = Some(next_tick);
        self.history = Some(updated);
        Ok(())
    }

    fn next_tick(&mut self, monotonic_ms: u64) -> Result<u32, StatsError> {
        let Some(prev) = self.last_tick else {
            self.first_monotonic_ms = Some(monotonic_ms);
            return Ok(0);
        };
        let min_next = prev.checked_add(1).ok_or(StatsError::TickExhausted)?;
        let computed = match self.first_monotonic_ms {
            Some(first) => {
                let elapsed_ticks = monotonic_ms.saturating_sub(first) / MX_INTERVAL_MS;
                u32::try_from(elapsed_ticks).unwrap_or(u32::MAX)
            }
            None => {
                self.first_monotonic_ms = Some(
                    monotonic_ms.saturating_sub(u64::from(min_next).saturating_mul(MX_INTERVAL_MS)),
                );
                min_next
            }
        };
        Ok(computed.max(min_next))
    }

    /// Returns the current retained [`History`], if initialized.
    #[must_use]
    pub fn history(&self) -> Option<&History> {
        self.history.as_ref()
    }

    /// Returns the current root `Node` for host state commit.
    #[must_use]
    pub fn state(&self) -> Node {
        if let Some(history) = &self.history {
            return history.to_node();
        }
        let empty = History::try_new(1, Vec::new(), Vec::new()).unwrap_or_else(|_| unreachable!());
        empty.to_node()
    }
}

fn collect_init_disks(readings: &ProcReadings<'_>) -> (Vec<String>, Vec<Option<Disk>>, bool) {
    let Some(mountinfo) = readings.mountinfo else {
        return (Vec::new(), Vec::new(), false);
    };
    let observed = parse_proc_mountinfo(mountinfo);
    let truncated = observed.len() > MX_MAX_MOUNTS;
    let mounts: Vec<String> = observed.into_iter().take(MX_MAX_MOUNTS).collect();
    let disks = mounts
        .iter()
        .map(|mount| disk_reading(mount, readings.disks))
        .collect();
    (mounts, disks, truncated)
}

fn collect_tick_disks(
    history_mounts: &[String],
    readings: &ProcReadings<'_>,
) -> (Vec<String>, Vec<Option<Disk>>, bool) {
    let mut new_mounts: Vec<String> = Vec::new();
    let mut truncated = false;
    if let Some(mountinfo) = readings.mountinfo {
        truncated = collect_new_mounts(history_mounts, mountinfo, &mut new_mounts);
    }
    let mut all_mounts: Vec<String> = history_mounts.to_vec();
    all_mounts.extend(new_mounts.iter().cloned());
    let disks = all_mounts
        .iter()
        .map(|mount| disk_reading(mount, readings.disks))
        .collect();
    (new_mounts, disks, truncated)
}

fn collect_new_mounts(
    history_mounts: &[String],
    mountinfo: &str,
    new_mounts: &mut Vec<String>,
) -> bool {
    let mut truncated = false;
    let mut budget = history_mounts.len();
    for observed_mount in parse_proc_mountinfo(mountinfo) {
        if history_mounts.iter().any(|mount| mount == &observed_mount)
            || new_mounts.iter().any(|mount| mount == &observed_mount)
        {
            continue;
        }
        if budget >= MX_MAX_MOUNTS {
            truncated = true;
            continue;
        }
        budget += 1;
        new_mounts.push(observed_mount);
    }
    truncated
}

fn disk_reading(mount: &str, readings: &[DiskReading<'_>]) -> Option<Disk> {
    let reading = readings
        .iter()
        .find(|reading| reading.mount_point == mount)?;
    let usage = reading.usage?;
    Disk::try_new(usage.total, usage.used).ok()
}
