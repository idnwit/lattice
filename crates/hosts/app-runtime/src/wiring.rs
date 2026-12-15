//! Wiring of verified cached packages into desired runner packages.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use lattice_app_host::{DesiredPackage, RunnerDriver, RunnerFactory};
use lattice_app_package::{Manifest, Package, PackageId, select};
use lattice_sync_state::Registry;
use lattice_wasm_engine::{
    CompiledRunnerV1_1, ProcessHost, RunnerGrants, RunnerInstanceV1_1, UnavailableProcessHost,
    WasmEngine, WasmEngineError,
};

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

/// Runner factory for a compiled 1.1.0 runner. The process daemon port is
/// not wired in this slice; [`UnavailableProcessHost`] refuses process calls
/// while init, intents, and state commits still run.
struct V1_1RunnerFactory {
    compiled: CompiledRunnerV1_1,
    process_host: Box<dyn Fn() -> Box<dyn ProcessHost> + Send + Sync>,
}

impl V1_1RunnerFactory {
    fn unavailable(compiled: CompiledRunnerV1_1) -> Self {
        Self {
            compiled,
            process_host: Box::new(|| Box::new(UnavailableProcessHost)),
        }
    }
}

impl RunnerFactory for V1_1RunnerFactory {
    fn instantiate_runner(&self) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        let instance = self.compiled.instantiate((self.process_host)())?;
        Ok(Box::new(V1_1RunnerDriver(instance)))
    }
}

/// Adapts one live 1.1.0 runner instance to the app-host runner driver.
struct V1_1RunnerDriver(RunnerInstanceV1_1);

impl RunnerDriver for V1_1RunnerDriver {
    fn init(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        self.0.init(params)
    }

    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        self.0.load(state)
    }

    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), WasmEngineError> {
        self.0.intent(method, payload)
    }

    fn state(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        self.0.state()
    }

    fn start_transaction_succeeded(&mut self) -> Result<(), WasmEngineError> {
        self.0.start_transaction_succeeded()
    }

    fn start_transaction_failed(&mut self) -> Result<(), WasmEngineError> {
        self.0.start_transaction_failed()
    }

    fn finish_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.0.finish_intent_transaction()
    }

    fn abort_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.0.abort_intent_transaction()
    }

    fn is_dead(&self) -> bool {
        self.0.is_dead()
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
        let manifest = package.manifest().clone();
        let runner_bytes = package.runner()?;
        let runner: Arc<dyn RunnerFactory> = if manifest.uses_v1_1_layout() {
            // v1 accepts built-in trusted packages only (PP-5, PP-12).
            let api = manifest.api_version();
            let grants =
                RunnerGrants::from_manifest(api.major, api.minor, manifest.spawn().len(), true);
            match self.engine.compile_runner_v1_1(runner_bytes, grants) {
                Ok(compiled) => Arc::new(V1_1RunnerFactory::unavailable(compiled)),
                Err(error) => Arc::new(RefusedRunner(error)),
            }
        } else {
            match self.engine.compile_runner(runner_bytes) {
                Ok(compiled) => Arc::new(compiled),
                Err(error) => Arc::new(RefusedRunner(error)),
            }
        };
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::sync::mpsc::{Receiver, sync_channel};

    use lattice_app_host::{AppHost, AppPackage, InstancePhase};
    use lattice_app_package_build::build_package;
    use lattice_sync_state::Registry;
    use lattice_wasm_engine::test_support::{
        RecordedProcessEvent, RecordedProcessOp, RecordingProcessHost,
    };
    use lattice_wasm_engine::{
        EngineLimits, ProcessHost, ProcessTransactionMode, RunnerGrants, WasmEngine,
    };
    use lattice_workspace::{InstanceId, instance_state_stream_name};

    use super::{V1_1RunnerFactory, Wiring};

    const CAPABILITY_RUNNER: &[u8] =
        include_bytes!("../../wasm-engine/fixtures/bin/capability-runner.component.wasm");

    const WITH_SPAWN: &str = r#"
id = "dev.lattice.capability"
version = "0.1.0"
api = "lattice:app@1.1.0"
instance_mode = "pane"
runner = "wasm"

[[spawn]]
name = "shell"
argv = ["sh"]
"#;

    const WITHOUT_SPAWN: &str = r#"
id = "dev.lattice.capability"
version = "0.1.0"
api = "lattice:app@1.1.0"
instance_mode = "pane"
runner = "wasm"
"#;

    fn wiring() -> Wiring {
        Wiring::new(WasmEngine::new(EngineLimits::default()).expect("engine"))
    }

    fn wire(manifest: &str) -> (BTreeSet<lattice_app_package::PackageId>, Wiring) {
        let package = build_package(
            manifest,
            Some(CAPABILITY_RUNNER.to_vec()),
            b"viewer".to_vec(),
        )
        .expect("package builds");
        let id = package.id();
        let bytes = package.encode();
        let mut wiring = wiring();
        let (desired, _) = wiring.wire(&BTreeSet::from([id]), |_| Some(bytes.clone()));
        assert_eq!(desired.len(), 1, "case=wired");
        (BTreeSet::from([id]), wiring)
    }

    #[test]
    fn wr_68_spawn_manifest_grants_process_and_wires_1_1_runner() {
        let (ids, wiring) = wire(WITH_SPAWN);
        let id = *ids.iter().next().expect("id");
        let wired = wiring.wired.get(&id).expect("wired package");
        let mut runner = wired
            .desired
            .runner_factory()
            .instantiate_runner()
            .expect("process grant compiles and instantiates");
        runner.init(b"").expect("init");
        let _state = runner.state().expect("state");
        runner
            .start_transaction_succeeded()
            .expect("start transaction commits");
    }

    #[test]
    fn wr_68_empty_spawn_manifest_cannot_grant_process_import() {
        let (ids, wiring) = wire(WITHOUT_SPAWN);
        let id = *ids.iter().next().expect("id");
        let wired = wiring.wired.get(&id).expect("wired package");
        let error = wired
            .desired
            .runner_factory()
            .instantiate_runner()
            .err()
            .expect("ungranted process import must fail");
        assert_eq!(error.code(), "wasm_engine.forbidden_import");
    }
    fn drain(rx: &Receiver<RecordedProcessEvent>) -> Vec<RecordedProcessEvent> {
        rx.try_iter().collect()
    }

    fn app_host_with_fake(manifest: &str) -> (AppHost, InstanceId, Receiver<RecordedProcessEvent>) {
        let package = build_package(
            manifest,
            Some(CAPABILITY_RUNNER.to_vec()),
            b"viewer".to_vec(),
        )
        .expect("package builds");
        let manifest = package.manifest().clone();
        let package_id = package.id();
        let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
        let compiled = engine
            .compile_runner_v1_1(
                CAPABILITY_RUNNER,
                RunnerGrants::from_manifest(
                    manifest.api_version().major,
                    manifest.api_version().minor,
                    manifest.spawn().len(),
                    true,
                ),
            )
            .expect("runner compiles");
        let (tx, rx) = sync_channel(64);
        let factory = V1_1RunnerFactory {
            compiled,
            process_host: Box::new(move || -> Box<dyn ProcessHost> {
                Box::new(RecordingProcessHost::new(tx.clone()))
            }),
        };
        let app_package = AppPackage {
            app_id: manifest.id().to_owned(),
            package_id: package_id.to_string(),
            schema_version: 1,
            registry: Registry::new,
            runner_factory: Arc::new(factory),
        };
        let mut host = AppHost::new().expect("host");
        host.register_package(app_package)
            .expect("package registers");
        let iid = InstanceId::new("00000000000000000000000000000001").expect("iid");
        host.start_instance(manifest.id(), iid.clone(), 1)
            .expect("instance starts");
        assert_eq!(
            host.instance_status(iid.as_str()).expect("status").phase,
            InstancePhase::Running
        );
        let _ = drain(&rx);
        (host, iid, rx)
    }

    fn intent_method(iid: &InstanceId, action: &str) -> String {
        format!("app.dev.lattice.capability.{iid}.{action}")
    }

    #[test]
    fn malformed_post_intent_state_aborts_and_discards_spawn_effects() {
        let (mut host, iid, rx) = app_host_with_fake(WITH_SPAWN);
        assert_eq!(
            host.handle_intent_method(&intent_method(&iid, "spawn_then_bad_state"), &[]),
            None
        );
        let events = drain(&rx);
        assert_eq!(
            events.first(),
            Some(&RecordedProcessEvent::Begin(ProcessTransactionMode::Live)),
            "case=transaction-begins"
        );
        assert!(
            matches!(
                &events[1],
                RecordedProcessEvent::Abort(ops)
                    if ops.len() == 1
                        && matches!(&ops[0], RecordedProcessOp::Spawn { proc: p, .. } if p.proc() == 7)
            ),
            "case=spawn-aborted events={events:?}"
        );
        assert!(
            !events.iter().any(|event| matches!(
                event,
                RecordedProcessEvent::Commit(ops) if ops.iter().any(|op| matches!(op, RecordedProcessOp::Spawn { .. }))
            )),
            "case=no-spawn-commit events={events:?}"
        );
    }

    #[test]
    fn host_apply_failure_aborts_effects_and_releases_spawn_reservation() {
        let (mut host, iid, rx) = app_host_with_fake(WITH_SPAWN);
        let stream = instance_state_stream_name(&iid);
        assert!(host.owner_mut().remove_stream(&stream));
        assert_eq!(
            host.handle_intent_method(&intent_method(&iid, "spawn_then_change_state"), &[]),
            None
        );
        let first = drain(&rx);
        assert_eq!(
            first.first(),
            Some(&RecordedProcessEvent::Begin(ProcessTransactionMode::Live)),
            "case=host-apply-failure-begins"
        );
        assert!(
            matches!(
                &first[1],
                RecordedProcessEvent::Abort(ops)
                    if ops.len() == 1
                        && matches!(&ops[0], RecordedProcessOp::Spawn { proc: p, .. } if p.proc() == 7)
            ),
            "case=host-apply-failure-aborts events={first:?}"
        );
        assert!(host.host_error().is_some(), "case=host-error");
        assert_eq!(
            host.handle_intent_method(&intent_method(&iid, "spawn"), &[]),
            None
        );
        let second = drain(&rx);
        assert_eq!(
            second.first(),
            Some(&RecordedProcessEvent::Begin(ProcessTransactionMode::Live)),
            "case=released-reservation-begins"
        );
        assert!(
            matches!(
                &second[1],
                RecordedProcessEvent::Abort(ops)
                    if ops.len() == 1
                        && matches!(&ops[0], RecordedProcessOp::Spawn { proc: p, .. } if p.proc() == 7)
            ),
            "case=released-reservation-reused events={second:?}"
        );
    }
}
