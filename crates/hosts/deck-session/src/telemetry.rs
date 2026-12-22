//! Worker-card telemetry read from confirmed `dev.lattice.stats` state (WSTAT-20).

use lattice_deck_model::{DiskTelemetry, WorkerTelemetry};
use lattice_metrics::{History, Sample};
use lattice_sync_state::Node;

const FULL_BP: u128 = 10_000;

/// Telemetry of the latest sample of a `metrics_history` v1 root node.
pub(crate) fn from_state(node: &Node) -> WorkerTelemetry {
    History::from_node(node).map_or_else(|_| WorkerTelemetry::empty(), |history| latest(&history))
}

fn latest(history: &History) -> WorkerTelemetry {
    let Some(sample) = history.samples().last() else {
        return WorkerTelemetry::empty();
    };
    let mem_bp = sample
        .mem()
        .and_then(|mem| share_bp(mem.used().into(), mem.total().into()));
    let disks = history
        .mounts()
        .iter()
        .enumerate()
        .map(|(index, mount)| {
            // A mount without a reading in this sample stays listed (WSTAT-25).
            let used_bp = sample
                .disks()
                .get(index)
                .copied()
                .flatten()
                .and_then(|disk| share_bp(disk.used().into(), disk.total().into()));
            DiskTelemetry::new(mount.clone(), used_bp)
        })
        .collect();
    WorkerTelemetry::new(mean_cpu_bp(sample), mem_bp).with_disks(disks, sample.disks_truncated())
}

fn mean_cpu_bp(sample: &Sample) -> Option<u16> {
    let (sum, count) = sample
        .cpu()?
        .iter()
        .flatten()
        .fold((0_u128, 0_u128), |(sum, count), value| {
            (sum + u128::from(*value), count + 1)
        });
    if count == 0 {
        return None;
    }
    u16::try_from(((sum + count / 2) / count).min(FULL_BP)).ok()
}

/// Rounds down, so rounding the result to a whole percent rounds only once.
fn share_bp(used: u128, total: u128) -> Option<u16> {
    if total == 0 {
        return None;
    }
    u16::try_from((used * FULL_BP / total).min(FULL_BP)).ok()
}

#[cfg(test)]
#[path = "telemetry_tests.rs"]
mod tests;
