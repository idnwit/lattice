//! Installed app package wiring.

use std::sync::Arc;

use lattice_sync_state::Registry;
use lattice_wasm_runtime::parse_app_intent_method;
use lattice_workspace::{IDIR_MAX_APP_BYTES, IDIR_MAX_PACKAGE_BYTES};

use crate::error::AppHostError;
use crate::runner::RunnerFactory;

const VALID_IID_PROBE: &str = "00000000000000000000000000000000";

/// One installed application package known to the worker host.
///
/// `registry` is a function pointer rather than a stored value so every use
/// constructs an independent schema registry without shared mutable state.
/// `runner_factory` is immutable behind `Arc`; each call must produce an
/// independent component instance.
#[derive(Clone)]
pub struct AppPackage {
    /// Canonical dotted application id used in PM-7 wire methods.
    pub app_id: String,
    /// Opaque package identifier projected into the instance directory.
    pub package_id: String,
    /// Schema version of this package's instance-state stream family.
    pub schema_version: u32,
    /// Constructor of the instance-state schema registry.
    pub registry: fn() -> Registry,
    /// Factory of independent runner component instances.
    pub runner_factory: Arc<dyn RunnerFactory>,
}

pub(crate) fn validate_package(package: &AppPackage) -> Result<(), AppHostError> {
    let probe = format!("app.{}.{VALID_IID_PROBE}.x", package.app_id);
    if parse_app_intent_method(&probe).is_err() || package.app_id.len() > IDIR_MAX_APP_BYTES {
        return Err(AppHostError::InvalidPackage {
            app_id: package.app_id.clone(),
            reason: "app_host.invalid_app_id",
        });
    }
    if package.package_id.is_empty() || package.package_id.len() > IDIR_MAX_PACKAGE_BYTES {
        return Err(AppHostError::InvalidPackage {
            app_id: package.app_id.clone(),
            reason: "app_host.invalid_package_id",
        });
    }
    Ok(())
}
