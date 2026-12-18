#![doc = include_str!("../README.md")]

mod package;

pub use lattice_files_common::{FILES_TYPE_NAME, files_registry};
pub use package::{
    APP_ID, CANONICAL_PACKAGE_ID, PACKAGE_BYTES, RUNNER_COMPONENT, SCHEMA_VERSION, VIEWER_COMPONENT,
};
