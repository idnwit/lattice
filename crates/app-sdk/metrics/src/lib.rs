#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

mod apply;
mod bounds;
mod codec;
mod domain;
mod error;
mod types;
mod validate;

#[cfg(test)]
mod tests;

pub use apply::{apply_patch, apply_patch_bytes};
pub use bounds::{
    METRICS_DOMAIN_TYPE, METRICS_SCHEMA_VERSION, METRICS_STREAM, MX_HISTORY_TICKS, MX_INTERVAL_MS,
    MX_MAX_CPU_HUNDREDTHS, MX_MAX_CPUS, MX_MAX_MOUNT_PATH_BYTES, MX_MAX_MOUNTS, MX_STALE_TICKS,
};
pub use codec::{decode_patch, decode_snapshot, encode_patch, encode_snapshot};
pub use domain::{
    MetricsHistoryDomain, MetricsValidatorV1, metrics_history_domain, metrics_registry_v1,
    validate_metrics_v1,
};
pub use error::MetricsError;
pub use types::{Disk, History, Load, Mem, Patch, Sample, Swap};
