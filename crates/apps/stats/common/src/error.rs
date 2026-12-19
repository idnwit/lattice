use lattice_metrics::MetricsError;
use thiserror::Error;

/// Errors produced by `dev.lattice.stats` runner and viewer logic.
#[derive(Debug, Error)]
pub enum StatsError {
    /// Committed state bytes are not a valid canonical `metrics_history` v1 node.
    #[error("invalid stats state")]
    InvalidState,
    /// Underlying `metrics_history` validation or patch error.
    #[error("metrics error: {0}")]
    Metrics(#[from] MetricsError),
    /// Tick counter overflowed `u32::MAX`.
    #[error("metrics tick counter exhausted")]
    TickExhausted,
}
