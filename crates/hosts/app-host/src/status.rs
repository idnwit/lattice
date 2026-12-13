//! Read-only instance status projection.

use crate::directory::InstancePhase;

/// Read-only snapshot of one instance slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceStatus {
    /// Canonical application id.
    pub app_id: String,
    /// Opaque package id.
    pub package_id: String,
    /// Projected lifecycle phase.
    pub phase: InstancePhase,
    /// Consecutive failed runner transactions.
    pub failure_count: u32,
    /// Incarnation of the instance state stream (ID-37).
    pub incarnation: u64,
    /// Whether a non-dead runner object is present.
    pub has_live_runner: bool,
    /// Instance state stream name.
    pub stream_name: String,
}
