//! Installed app package wiring.

use std::sync::Arc;

use lattice_app_package::{Manifest, PackageId};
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
    /// Whether the manifest declares spawn templates and grants process use.
    pub process_using: bool,
    /// Manifest-declared read-only query action names (WH-63).
    pub queries: Vec<String>,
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

/// One desired package with its runtime wiring (PP-44).
///
/// The application id and directory package id come from the verified
/// manifest and package id, so they cannot disagree with the wiring.
#[derive(Clone)]
pub struct DesiredPackage {
    id: PackageId,
    manifest: Manifest,
    runtime: AppPackage,
}

impl DesiredPackage {
    /// Wires one verified package to its state schema and runner factory.
    pub fn new(
        id: PackageId,
        manifest: Manifest,
        schema_version: u32,
        registry: fn() -> Registry,
        runner_factory: Arc<dyn RunnerFactory>,
    ) -> Self {
        let runtime = AppPackage {
            app_id: manifest.id().to_owned(),
            package_id: id.to_string(),
            schema_version,
            registry,
            runner_factory,
            process_using: !manifest.spawn().is_empty(),
            queries: manifest.queries().to_vec(),
        };
        Self {
            id,
            manifest,
            runtime,
        }
    }

    /// The package identifier.
    pub const fn id(&self) -> PackageId {
        self.id
    }

    /// The validated manifest.
    pub(crate) const fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub(crate) const fn runtime(&self) -> &AppPackage {
        &self.runtime
    }

    /// The runner factory wired to this package.
    pub fn runner_factory(&self) -> &Arc<dyn RunnerFactory> {
        &self.runtime.runner_factory
    }
}
