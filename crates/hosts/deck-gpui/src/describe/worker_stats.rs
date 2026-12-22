//! Worker stats widget of `docs/specs/apps/06-worker-stats.md`.

use gpui::Rgba;
use lattice_deck_model::WorkerTelemetry;

use crate::describe::glyph::{Glyph, failed_glyph, waiting_glyph};
use crate::tokens::color;

/// Shown percent from which a value is `high` (WSTAT-23).
const HIGH_PERCENT: u16 = 85;
/// Shown percent from which a value is `critical` (WSTAT-23).
const CRITICAL_PERCENT: u16 = 95;
/// Copy of a value without a reading (WSTAT-25).
const MISSING: &str = "—";

/// Usage level of one shown value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UsageLevel {
    /// Below 85%, or missing.
    Normal,
    /// 85% to 94%.
    High,
    /// 95% and above.
    Critical,
}

impl UsageLevel {
    /// Mark drawn beside the value, so level never rests on hue alone (WSTAT-24).
    pub(crate) fn mark(self) -> Option<Glyph> {
        match self {
            Self::Normal => None,
            Self::High => Some(waiting_glyph()),
            Self::Critical => Some(failed_glyph()),
        }
    }

    /// Icon and text hue.
    pub(crate) fn hue(self) -> Rgba {
        self.mark().map_or(color::FG_MUTED, |mark| mark.hue)
    }
}

/// One usage value: whole-percent copy and level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UsageDesc {
    /// `42%`, or `—` when missing.
    pub(crate) text: String,
    /// Level of the shown percent.
    pub(crate) level: UsageLevel,
}

/// Describes a used share in basis points.
pub(crate) fn describe_usage(used_bp: Option<u16>) -> UsageDesc {
    let Some(bp) = used_bp else {
        return UsageDesc {
            text: MISSING.to_owned(),
            level: UsageLevel::Normal,
        };
    };
    let percent = (bp.min(10_000) + 50) / 100;
    let level = match percent {
        CRITICAL_PERCENT.. => UsageLevel::Critical,
        HIGH_PERCENT.. => UsageLevel::High,
        _ => UsageLevel::Normal,
    };
    UsageDesc {
        text: format!("{percent}%"),
        level,
    }
}

/// One mount row of the expanded widget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiskRowDesc {
    /// Mount path on one line.
    pub(crate) mount: String,
    /// Used share.
    pub(crate) usage: UsageDesc,
}

/// The whole widget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkerStatsDesc {
    /// Mean CPU busy share.
    pub(crate) cpu: UsageDesc,
    /// Memory used share.
    pub(crate) mem: UsageDesc,
    /// Used share of `/`.
    pub(crate) disk: UsageDesc,
    /// Every mount, in reported order.
    pub(crate) disks: Vec<DiskRowDesc>,
    /// Whether the worker skipped mounts past its cap.
    pub(crate) disks_truncated: bool,
}

impl WorkerStatsDesc {
    /// Accessible summary of the three values.
    pub(crate) fn aria(&self) -> String {
        format!(
            "CPU {}, RAM {}, disk / {}",
            self.cpu.text, self.mem.text, self.disk.text
        )
    }
}

/// Describes the latest telemetry of one worker (WSTAT-22, WSTAT-26).
pub(crate) fn describe_worker_stats(telemetry: &WorkerTelemetry) -> WorkerStatsDesc {
    WorkerStatsDesc {
        cpu: describe_usage(telemetry.cpu_bp()),
        mem: describe_usage(telemetry.mem_bp()),
        disk: describe_usage(telemetry.root_disk_bp()),
        disks: telemetry
            .disks()
            .iter()
            .map(|disk| DiskRowDesc {
                mount: one_line(disk.mount()),
                usage: describe_usage(disk.used_bp()),
            })
            .collect(),
        disks_truncated: telemetry.disks_truncated(),
    }
}

/// A mount path may hold any byte but NUL, so a newline must not break the row.
fn one_line(path: &str) -> String {
    path.replace(char::is_control, "\u{FFFD}")
}

#[cfg(test)]
#[path = "worker_stats_tests.rs"]
mod tests;
