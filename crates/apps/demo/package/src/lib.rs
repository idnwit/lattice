#![doc = include_str!("../README.md")]

mod package;

#[cfg(test)]
mod tests;

pub use lattice_demo_common::demo_registry;
pub use package::{
    APP_ID, CANONICAL_PACKAGE_ID, PACKAGE_BYTES, PACKAGE_ID, RUNNER_COMPONENT, SCHEMA_VERSION,
    VIEWER_COMPONENT,
};
