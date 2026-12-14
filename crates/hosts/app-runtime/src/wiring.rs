//! Wiring of verified cached packages into desired runner packages.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use lattice_app_host::{DesiredPackage, RunnerDriver, RunnerFactory};
use lattice_app_package::{Manifest, Package, PackageId, select};
use lattice_sync_state::Registry;
use lattice_wasm_engine::{WasmEngine, WasmEngineError};

/// The instance-state schema of one application id (ID-27, SP-118).
#[derive(Clone, Copy, Debug)]
pub struct StateSchema {
    /// The `hello` schema version of the app's state streams.
    pub schema_version: u32,
    /// Constructor of the app's schema registry.
    pub registry: fn() -> Registry,
}

/// The schema of an app no spec gives one: version 1 (ID-27) and no
/// whole-tree validator (SP-118).
const DEFAULT_SCHEMA: StateSchema = StateSchema {
    schema_version: 1,
    registry: Registry::new,
};

/// A runner whose component the engine refused, such as one importing an
/// ungranted capability (WR-19, WA-2): every instantiation fails with the
/// compile error, so its instances end `failed` and never run.
struct RefusedRunner(WasmEngineError);

impl RunnerFactory for RefusedRunner {
    fn instantiate_runner(&self) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        Err(self.0.clone())
    }
}

/// One wired package: its manifest for selection and its host wiring.
struct Wired {
    manifest: Manifest,
    desired: DesiredPackage,
}

/// Compiles each available package once and keeps its wiring.
pub(crate) struct Wiring {
    engine: WasmEngine,
    schemas: BTreeMap<String, StateSchema>,
    wired: BTreeMap<PackageId, Wired>,
}

impl Wiring {
    pub(crate) const fn new(engine: WasmEngine) -> Self {
        Self {
            engine,
            schemas: BTreeMap::new(),
            wired: BTreeMap::new(),
        }
    }

    pub(crate) fn register_schema(&mut self, app_id: String, schema: StateSchema) {
        self.schemas.insert(app_id, schema);
    }

    /// The desired wiring of `available`, reading uncached bytes through
    /// `read`, and the PP-17 selection among them.
    ///
    /// A package whose bytes are unreadable or fail verification is left
    /// out (PP-10), as is a runner-less one: the runner host cannot run it.
    pub(crate) fn wire(
        &mut self,
        available: &BTreeSet<PackageId>,
        mut read: impl FnMut(&PackageId) -> Option<Vec<u8>>,
    ) -> (Vec<DesiredPackage>, BTreeSet<PackageId>) {
        self.wired.retain(|id, _| available.contains(id));
        for id in available {
            if self.wired.contains_key(id) {
                continue;
            }
            let wired = read(id).and_then(|bytes| self.wire_one(*id, &bytes));
            if let Some(wired) = wired {
                self.wired.insert(*id, wired);
            }
        }
        let selected = select(self.wired.iter().map(|(id, wired)| (*id, &wired.manifest)))
            .into_values()
            .collect();
        let desired = self
            .wired
            .values()
            .map(|wired| wired.desired.clone())
            .collect();
        (desired, selected)
    }

    /// Wires one cached package by its identifier for pane-mode restart
    /// (IDR-4); the calling package lookup already verified its bytes.
    pub(crate) fn wire_cached(&self, id: PackageId, bytes: &[u8]) -> Option<DesiredPackage> {
        self.wire_one(id, bytes).map(|wired| wired.desired)
    }

    fn wire_one(&self, id: PackageId, bytes: &[u8]) -> Option<Wired> {
        let package = Package::decode_verified(bytes, &id).ok()?;
        let runner: Arc<dyn RunnerFactory> = match self.engine.compile_runner(package.runner()?) {
            Ok(compiled) => Arc::new(compiled),
            Err(error) => Arc::new(RefusedRunner(error)),
        };
        let manifest = package.manifest().clone();
        let schema = self
            .schemas
            .get(manifest.id())
            .copied()
            .unwrap_or(DEFAULT_SCHEMA);
        let desired = DesiredPackage::new(
            id,
            manifest.clone(),
            schema.schema_version,
            schema.registry,
            runner,
        );
        Some(Wired { manifest, desired })
    }
}
