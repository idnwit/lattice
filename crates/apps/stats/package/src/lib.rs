#![doc = include_str!("../README.md")]

mod package;

pub use lattice_stats_common::{
    METRICS_DOMAIN_TYPE, StatsSummary, stats_registry, summary_from_state,
};
pub use package::{
    APP_ID, CANONICAL_PACKAGE_ID, PACKAGE_BYTES, RUNNER_COMPONENT, SCHEMA_VERSION, VIEWER_COMPONENT,
};
