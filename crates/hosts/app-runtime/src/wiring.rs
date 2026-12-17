//! Wiring of verified cached packages into desired runner packages.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use lattice_app_host::{DesiredPackage, RunnerDriver, RunnerFactory};
use lattice_app_package::{Manifest, Package, PackageId, ResourcePrefix, select};
use std::path::PathBuf;

use crate::fs_host::ProjectFsHost;
use lattice_app_host::{ProcessRecord, ProcessRecovery, RunnerContext};
use lattice_proc_host::{
    DaemonProcessHost, ExitSnapshot as HostExit, ProcHostConfig, ProcessSnapshot, ReplayTable,
    SpawnTemplate as HostSpawnTemplate,
};
use lattice_sync_state::Registry;
use lattice_wasm_engine::{
    AsyncWasmEngine, ClosureFsReadHost, CompiledRunnerV1_1, CompiledRunnerV1_2, ProcessHost,
    RunnerGrants, RunnerInstanceV1_1, RunnerInstanceV1_2, UnavailableProcessHost, WasmEngine,
    WasmEngineError,
};
use lattice_wasm_runtime::{ExitStatus, ProcessError};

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

/// Process daemon wiring attached by the worker runtime at startup.
#[derive(Clone, Debug)]
pub(crate) struct DaemonWiring {
    pub(crate) socket: PathBuf,
    pub(crate) shell: String,
}

/// Runner factory for a compiled 1.1.0 runner with its process host port.
struct V1_1RunnerFactory {
    compiled: CompiledRunnerV1_1,
    templates: Vec<HostSpawnTemplate>,
    daemon: Option<DaemonWiring>,
    test_host: Option<Box<dyn Fn() -> Box<dyn ProcessHost> + Send + Sync>>,
}

impl V1_1RunnerFactory {
    fn with_daemon(
        compiled: CompiledRunnerV1_1,
        templates: Vec<HostSpawnTemplate>,
        daemon: Option<DaemonWiring>,
    ) -> Self {
        Self {
            compiled,
            templates,
            daemon,
            test_host: None,
        }
    }

    #[cfg(test)]
    fn with_test_host(
        compiled: CompiledRunnerV1_1,
        host: Box<dyn Fn() -> Box<dyn ProcessHost> + Send + Sync>,
    ) -> Self {
        Self {
            compiled,
            templates: Vec::new(),
            daemon: None,
            test_host: Some(host),
        }
    }

    fn instantiate_with(
        &self,
        context: Option<&RunnerContext<'_>>,
    ) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        if let Some(factory) = &self.test_host {
            let host = factory();
            let instance = self.compiled.instantiate(host)?;
            return Ok(Box::new(V1_1RunnerDriver(instance)));
        }
        let host: Box<dyn ProcessHost> = match (&self.daemon, context) {
            (Some(daemon), Some(context)) if !self.templates.is_empty() => {
                Box::new(self.daemon_host(daemon, context)?)
            }
            _ => Box::new(UnavailableProcessHost),
        };
        let instance = self.compiled.instantiate(host)?;
        Ok(Box::new(V1_1RunnerDriver(instance)))
    }

    fn daemon_host(
        &self,
        daemon: &DaemonWiring,
        context: &RunnerContext<'_>,
    ) -> Result<DaemonProcessHost, WasmEngineError> {
        let cwd = context
            .cwd
            .clone()
            .ok_or(WasmEngineError::Process(ProcessError::InvalidTemplate))?;
        let recovery = match context.recovery {
            Some(recovery) => Some(replay_table(recovery)?),
            None => None,
        };
        let config = ProcHostConfig::try_new(
            daemon.socket.clone(),
            context.iid.as_str().to_owned(),
            self.templates.clone(),
            cwd,
            daemon.shell.clone(),
            recovery,
        )
        .map_err(|_| WasmEngineError::Process(ProcessError::InvalidTemplate))?;
        DaemonProcessHost::new(config)
            .map_err(|_| WasmEngineError::Process(ProcessError::SpawnFailed))
    }
}

fn replay_table(recovery: &ProcessRecovery) -> Result<ReplayTable, WasmEngineError> {
    let mut records = Vec::with_capacity(recovery.processes().len());
    for record in recovery.processes() {
        records.push(process_snapshot(record)?);
    }
    ReplayTable::new(
        records,
        recovery.start_off(),
        recovery.end_off(),
        recovery.start_seq(),
        recovery.next_seq(),
        recovery.gap(),
    )
    .map_err(WasmEngineError::Process)
}

fn process_snapshot(record: &ProcessRecord) -> Result<ProcessSnapshot, WasmEngineError> {
    let exit = record.exit().map(|status| match status {
        ExitStatus::Code(code) => HostExit::Code(code),
        ExitStatus::Signal(signal) => HostExit::Signal(signal),
    });
    ProcessSnapshot::try_new(
        record.proc(),
        record.epoch(),
        record.template().to_owned(),
        record.pid(),
        record.size().cols(),
        record.size().rows(),
        exit,
    )
    .map_err(WasmEngineError::Process)
}

impl RunnerFactory for V1_1RunnerFactory {
    fn instantiate_runner(&self) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        self.instantiate_with(None)
    }

    fn instantiate_runner_with(
        &self,
        context: &RunnerContext<'_>,
    ) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        self.instantiate_with(Some(context))
    }
}

/// Builds the process host port of one runner instance.
pub(crate) fn build_process_host(
    daemon: Option<&DaemonWiring>,
    templates: &[HostSpawnTemplate],
    context: Option<&RunnerContext<'_>>,
) -> Result<Box<dyn ProcessHost>, WasmEngineError> {
    match (daemon, context) {
        (Some(daemon), Some(context)) if !templates.is_empty() => {
            Ok(Box::new(daemon_host(daemon, templates, context)?))
        }
        _ => Ok(Box::new(UnavailableProcessHost)),
    }
}

fn daemon_host(
    daemon: &DaemonWiring,
    templates: &[HostSpawnTemplate],
    context: &RunnerContext<'_>,
) -> Result<DaemonProcessHost, WasmEngineError> {
    let cwd = context
        .cwd
        .clone()
        .ok_or(WasmEngineError::Process(ProcessError::InvalidTemplate))?;
    let recovery = match context.recovery {
        Some(recovery) => Some(replay_table(recovery)?),
        None => None,
    };
    let config = ProcHostConfig::try_new(
        daemon.socket.clone(),
        context.iid.as_str().to_owned(),
        templates.to_vec(),
        cwd,
        daemon.shell.clone(),
        recovery,
    )
    .map_err(|_| WasmEngineError::Process(ProcessError::InvalidTemplate))?;
    DaemonProcessHost::new(config).map_err(|_| WasmEngineError::Process(ProcessError::SpawnFailed))
}

/// Runner factory for a compiled 1.2.0 runner with its process and FS ports.
struct V1_2RunnerFactory {
    compiled: CompiledRunnerV1_2,
    templates: Vec<HostSpawnTemplate>,
    daemon: Option<DaemonWiring>,
    fs_resources: Vec<ResourcePrefix>,
    fs_denied: Vec<PathBuf>,
}

impl V1_2RunnerFactory {
    fn new(
        compiled: CompiledRunnerV1_2,
        templates: Vec<HostSpawnTemplate>,
        daemon: Option<DaemonWiring>,
        fs_resources: Vec<ResourcePrefix>,
        fs_denied: Vec<PathBuf>,
    ) -> Self {
        Self {
            compiled,
            templates,
            daemon,
            fs_resources,
            fs_denied,
        }
    }

    fn instantiate_with(
        &self,
        context: Option<&RunnerContext<'_>>,
    ) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        let process = self.process_host(context)?;
        let project_root = context
            .and_then(|context| context.project_root)
            .map(PathBuf::from);
        let fs = ProjectFsHost::new(
            project_root,
            self.fs_resources.clone(),
            self.fs_denied.clone(),
        );
        let read_dir_host = fs.clone();
        let stat_host = fs.clone();
        let fs_port = ClosureFsReadHost::new(
            move |path| read_dir_host.read_dir(path),
            move |path| stat_host.stat(path),
            move |path| fs.read_text(path),
        );
        let instance = self.compiled.instantiate(process, fs_port)?;
        Ok(Box::new(V1_2RunnerDriver(instance)))
    }

    fn process_host(
        &self,
        context: Option<&RunnerContext<'_>>,
    ) -> Result<Box<dyn ProcessHost>, WasmEngineError> {
        build_process_host(self.daemon.as_ref(), &self.templates, context)
    }
}

impl RunnerFactory for V1_2RunnerFactory {
    fn instantiate_runner(&self) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        self.instantiate_with(None)
    }

    fn instantiate_runner_with(
        &self,
        context: &RunnerContext<'_>,
    ) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        self.instantiate_with(Some(context))
    }
}

/// Adapts one live 1.2.0 runner instance to the app-host runner driver.
struct V1_2RunnerDriver(RunnerInstanceV1_2);

impl RunnerDriver for V1_2RunnerDriver {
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

    fn init_replay(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        self.0.init_replay(params)
    }

    fn process_event(
        &mut self,
        event: &lattice_wasm_runtime::ProcessEvent,
    ) -> Result<(), WasmEngineError> {
        self.0.process_event(event)
    }

    fn state_delta(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        self.0.state_delta()
    }

    fn query(&mut self, method: &str, payload: &[u8]) -> Result<Vec<u8>, WasmEngineError> {
        self.0.query(method, payload)
    }

    fn finish_process_event_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.0.finish_process_event_transaction()
    }

    fn abort_process_event_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.0.abort_process_event_transaction()
    }

    fn finish_query_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.0.finish_query_transaction()
    }

    fn abort_query_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.0.abort_query_transaction()
    }

    fn take_finish_committed(&mut self) -> bool {
        self.0.take_finish_committed()
    }

    fn is_dead(&self) -> bool {
        self.0.is_dead()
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

    fn init_replay(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        self.0.init_replay(params)
    }

    fn process_event(
        &mut self,
        event: &lattice_wasm_runtime::ProcessEvent,
    ) -> Result<(), WasmEngineError> {
        self.0.process_event(event)
    }

    fn state_delta(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        self.0.state_delta()
    }

    fn query(&mut self, method: &str, payload: &[u8]) -> Result<Vec<u8>, WasmEngineError> {
        self.0.query(method, payload)
    }

    fn finish_process_event_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.0.finish_process_event_transaction()
    }

    fn abort_process_event_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.0.abort_process_event_transaction()
    }

    fn finish_query_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.0.finish_query_transaction()
    }

    fn abort_query_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.0.abort_query_transaction()
    }

    fn take_finish_committed(&mut self) -> bool {
        self.0.take_finish_committed()
    }

    fn is_dead(&self) -> bool {
        self.0.is_dead()
    }
}

fn host_templates(
    manifest: &lattice_app_package::Manifest,
) -> Result<Vec<HostSpawnTemplate>, ProcessError> {
    manifest
        .spawn()
        .iter()
        .map(|template| {
            HostSpawnTemplate::try_new(
                template.name().to_owned(),
                template.argv().to_vec(),
                template.env().to_vec(),
            )
        })
        .collect()
}

/// One wired package: its manifest for selection and its host wiring.
struct Wired {
    manifest: Manifest,
    desired: DesiredPackage,
}

/// Compiles each available package once and keeps its wiring.
pub(crate) struct Wiring {
    engine: WasmEngine,
    async_engine: AsyncWasmEngine,
    schemas: BTreeMap<String, StateSchema>,
    wired: BTreeMap<PackageId, Wired>,
    daemon: Option<DaemonWiring>,
    fs_denied: Vec<PathBuf>,
}

impl Wiring {
    /// Creates one wiring facade owning both the legacy sync engine and the
    /// 1.3.0 async engine derived from its limits.
    ///
    /// # Errors
    ///
    /// [`crate::RuntimeError::Engine`] when wasmtime rejects the async
    /// engine configuration.
    pub(crate) fn new(engine: WasmEngine) -> Result<Self, crate::RuntimeError> {
        let async_engine = AsyncWasmEngine::new(engine.limits())?;
        Ok(Self {
            engine,
            async_engine,
            schemas: BTreeMap::new(),
            wired: BTreeMap::new(),
            daemon: None,
            fs_denied: Vec::new(),
        })
    }

    /// Installs the canonical denied objects of FS-28 for project FS reads.
    pub(crate) fn set_fs_denied(&mut self, denied: Vec<PathBuf>) {
        if self.fs_denied != denied {
            self.fs_denied = denied;
            self.wired.clear();
        }
    }

    /// Attaches the process daemon socket and worker shell; existing wired
    /// packages are recompiled on the next reconcile.
    pub(crate) fn set_process(&mut self, socket: PathBuf, shell: String) {
        self.daemon = Some(DaemonWiring { socket, shell });
        self.wired.clear();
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
        let schema = self
            .schemas
            .get(manifest.id())
            .copied()
            .unwrap_or(DEFAULT_SCHEMA);
        let runner: Arc<dyn RunnerFactory> = if manifest.uses_v1_3_layout() {
            match self.wire_v1_3(&manifest, runner_bytes) {
                Ok(factory) => factory,
                Err(error) => Arc::new(RefusedRunner(error)),
            }
        } else if manifest.uses_v1_2_layout() {
            match self.wire_v1_2(&manifest, runner_bytes) {
                Ok(factory) => factory,
                Err(error) => Arc::new(RefusedRunner(error)),
            }
        } else if manifest.uses_v1_1_layout() {
            match self.wire_v1_1(&manifest, runner_bytes) {
                Ok(factory) => factory,
                Err(error) => Arc::new(RefusedRunner(error)),
            }
        } else {
            match self.engine.compile_runner(runner_bytes) {
                Ok(compiled) => Arc::new(compiled),
                Err(error) => Arc::new(RefusedRunner(error)),
            }
        };
        let desired = DesiredPackage::new(
            id,
            manifest.clone(),
            schema.schema_version,
            schema.registry,
            runner,
        );
        Some(Wired { manifest, desired })
    }

    fn wire_v1_1(
        &self,
        manifest: &lattice_app_package::Manifest,
        runner_bytes: &[u8],
    ) -> Result<Arc<dyn RunnerFactory>, WasmEngineError> {
        // v1 accepts built-in trusted packages only (PP-5, PP-12).
        let api = manifest.api_version();
        let grants =
            RunnerGrants::from_manifest(api.major, api.minor, manifest.spawn().len(), true);
        let templates = host_templates(manifest).map_err(WasmEngineError::Process)?;
        let compiled = self.engine.compile_runner_v1_1(runner_bytes, grants)?;
        Ok(Arc::new(V1_1RunnerFactory::with_daemon(
            compiled,
            templates,
            self.daemon.clone(),
        )))
    }

    fn wire_v1_2(
        &self,
        manifest: &lattice_app_package::Manifest,
        runner_bytes: &[u8],
    ) -> Result<Arc<dyn RunnerFactory>, WasmEngineError> {
        let api = manifest.api_version();
        let fs_resources = manifest.fs_read_resources().unwrap_or_default();
        let grants = RunnerGrants::from_manifest_with_fs(
            api.major,
            api.minor,
            manifest.spawn().len(),
            fs_resources.len(),
            true,
        );
        let resources = fs_resources
            .iter()
            .map(|resource| ResourcePrefix::parse(resource))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| WasmEngineError::Engine)?;
        let templates = host_templates(manifest).map_err(WasmEngineError::Process)?;
        let compiled = self.engine.compile_runner_v1_2(runner_bytes, grants)?;
        Ok(Arc::new(V1_2RunnerFactory::new(
            compiled,
            templates,
            self.daemon.clone(),
            resources,
            self.fs_denied.clone(),
        )))
    }

    fn wire_v1_3(
        &self,
        manifest: &lattice_app_package::Manifest,
        runner_bytes: &[u8],
    ) -> Result<Arc<dyn RunnerFactory>, WasmEngineError> {
        let templates = host_templates(manifest).map_err(WasmEngineError::Process)?;
        crate::wiring_v1_3::wire(
            &self.async_engine,
            manifest,
            runner_bytes,
            templates,
            self.daemon.clone(),
            &self.fs_denied,
        )
        .map(|factory| Arc::new(factory) as Arc<dyn RunnerFactory>)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::num::NonZeroU64;
    use std::sync::Arc;
    use std::sync::mpsc::{Receiver, sync_channel};

    use lattice_app_host::{
        AppHost, AppPackage, InstancePhase, ProjectId, RunnerFactory, scoped_iid,
    };
    use lattice_app_package::InstanceMode;
    use lattice_app_package_build::build_package;
    use lattice_sync_state::Registry;
    use lattice_wasm_engine::test_support::{
        RecordedProcessEvent, RecordedProcessOp, RecordingProcessHost,
    };
    use lattice_wasm_engine::{
        EngineLimits, ProcessHost, ProcessTransactionMode, RunnerGrants, WasmEngine,
    };
    use lattice_wasm_runtime::IntentResult;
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
        Wiring::new(WasmEngine::new(EngineLimits::default()).expect("engine")).expect("wiring")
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

    const FS_RUNNER: &[u8] =
        include_bytes!("../../wasm-engine/fixtures/bin/fs-runner.component.wasm");

    const WITH_FS_READ: &str = r#"
id = "dev.lattice.fs"
version = "0.1.0"
api = "lattice:app@1.2.0"
instance_mode = "pane"
runner = "wasm"

[[capabilities]]
name = "fs-read"
resources = ["project:src"]
"#;

    const WITHOUT_FS_READ: &str = r#"
id = "dev.lattice.fs"
version = "0.1.0"
api = "lattice:app@1.2.0"
instance_mode = "pane"
runner = "wasm"
"#;

    fn wire_fs(manifest: &str) -> (BTreeSet<lattice_app_package::PackageId>, Wiring) {
        let package = build_package(manifest, Some(FS_RUNNER.to_vec()), b"viewer".to_vec())
            .expect("package builds");
        let id = package.id();
        let bytes = package.encode();
        let mut wiring = wiring();
        let (desired, _) = wiring.wire(&BTreeSet::from([id]), |_| Some(bytes.clone()));
        assert_eq!(desired.len(), 1, "case=wired");
        (BTreeSet::from([id]), wiring)
    }

    fn fs_context<'a>(
        iid: &'a InstanceId,
        project: Option<&'a lattice_app_host::ProjectId>,
        project_root: Option<&'a str>,
    ) -> lattice_app_host::RunnerContext<'a> {
        lattice_app_host::RunnerContext {
            iid,
            project,
            project_root,
            cwd: None,
            recovery: None,
        }
    }

    fn fs_ready(
        wiring: &Wiring,
        ids: &BTreeSet<lattice_app_package::PackageId>,
        project: Option<&lattice_app_host::ProjectId>,
        root: Option<&str>,
    ) -> Box<dyn lattice_app_host::RunnerDriver> {
        let id = *ids.iter().next().expect("id");
        let wired = wiring.wired.get(&id).expect("wired package");
        let iid = InstanceId::new("00000000000000000000000000000009").expect("iid");
        let context = fs_context(&iid, project, root);
        let mut runner = wired
            .desired
            .runner_factory()
            .instantiate_runner_with(&context)
            .expect("1.2 runner instantiates");
        runner.init(b"").expect("init");
        assert_eq!(runner.state().expect("state"), vec![0]);
        runner
            .start_transaction_succeeded()
            .expect("start transaction commits");
        runner
    }

    fn fs_intent(
        runner: &mut Box<dyn lattice_app_host::RunnerDriver>,
        method: &str,
        payload: &[u8],
    ) -> Result<(), lattice_wasm_engine::WasmEngineError> {
        let result = runner.intent(method, payload);
        runner.state().expect("post-intent state");
        runner
            .finish_intent_transaction()
            .expect("intent boundary closes");
        result
    }

    #[test]
    fn v1_2_project_bound_fs_read_uses_declared_prefix_and_project_root() {
        let root_dir = tempfile::tempdir().expect("project tempdir");
        let root = root_dir.path().canonicalize().expect("canonical root");
        std::fs::create_dir(root.join("src")).expect("mkdir");
        std::fs::write(root.join("src/a.txt"), b"hi").expect("write");
        std::fs::write(root.join("other.txt"), b"no").expect("write");
        let root_text = root.display().to_string();
        let (ids, wiring) = wire_fs(WITH_FS_READ);
        let project = lattice_app_host::ProjectId::new("11111111111111111111111111111111");
        let mut runner = fs_ready(&wiring, &ids, project.as_ref(), Some(&root_text));
        assert_eq!(fs_intent(&mut runner, "read_text", b"src/a.txt"), Ok(()));
        assert_eq!(
            fs_intent(&mut runner, "read_text", b"other.txt"),
            Err(lattice_wasm_engine::WasmEngineError::AppError(
                "denied".to_owned()
            ))
        );
        assert_eq!(
            fs_intent(&mut runner, "read_text", b"../outside"),
            Err(lattice_wasm_engine::WasmEngineError::AppError(
                "denied".to_owned()
            ))
        );
        assert_eq!(
            fs_intent(&mut runner, "read_text", b"src/missing"),
            Err(lattice_wasm_engine::WasmEngineError::AppError(
                "not-found".to_owned()
            ))
        );
    }

    #[test]
    fn v1_2_worker_mode_without_project_fails_fs_reads_denied() {
        let (ids, wiring) = wire_fs(WITH_FS_READ);
        let mut runner = fs_ready(&wiring, &ids, None, None);
        assert_eq!(
            fs_intent(&mut runner, "read_text", b"src/a.txt"),
            Err(lattice_wasm_engine::WasmEngineError::AppError(
                "denied".to_owned()
            ))
        );
    }

    #[test]
    fn v1_2_missing_fs_declaration_fails_import_closed() {
        let (ids, wiring) = wire_fs(WITHOUT_FS_READ);
        let id = *ids.iter().next().expect("id");
        let wired = wiring.wired.get(&id).expect("wired package");
        let iid = InstanceId::new("00000000000000000000000000000009").expect("iid");
        let context = fs_context(&iid, None, None);
        let error = wired
            .desired
            .runner_factory()
            .instantiate_runner_with(&context)
            .err()
            .expect("ungranted fs-host import must fail");
        assert_eq!(error.code(), "wasm_engine.forbidden_import");
    }

    #[test]
    fn v1_2_recovery_keeps_project_root_for_fs_reads() {
        let root_dir = tempfile::tempdir().expect("project tempdir");
        let root = root_dir.path().canonicalize().expect("canonical root");
        std::fs::create_dir(root.join("src")).expect("mkdir");
        std::fs::write(root.join("src/a.txt"), b"hi").expect("write");
        let manifest =
            WITH_FS_READ.replace("instance_mode = \"pane\"", "instance_mode = \"project\"");
        let (ids, wiring) = wire_fs(&manifest);
        let id = *ids.iter().next().expect("id");
        let desired = wiring.wired.get(&id).expect("wired").desired.clone();
        let project = ProjectId::new("11111111111111111111111111111111").expect("project");
        let mut host = AppHost::new().expect("host");
        host.set_project_folders(BTreeMap::from([(
            project.as_str().to_owned(),
            root.display().to_string(),
        )]));
        let mut incarnation = 0_u64;
        let outcomes = host.reconcile(
            std::slice::from_ref(&desired),
            BTreeSet::from([project.clone()]),
            &mut || {
                incarnation = incarnation.saturating_add(1);
                NonZeroU64::new(incarnation).expect("nonzero incarnation")
            },
        );
        for (_, outcome) in &outcomes {
            assert!(outcome.is_ok(), "case=reconcile outcome={outcome:?}");
        }
        let iid = scoped_iid(InstanceMode::Project, "dev.lattice.fs", Some(&project));
        assert_eq!(
            host.instance_status(iid.as_str()).expect("status").phase,
            InstancePhase::Running,
            "case=started"
        );
        let method = format!("app.dev.lattice.fs.{}.read_text", iid.as_str());
        assert_eq!(
            host.handle_intent_method(&method, b"src/a.txt"),
            Some(IntentResult::Ok),
            "case=before-recovery"
        );
        assert_eq!(
            host.handle_intent_method(&method, b"trap"),
            None,
            "case=trap-resets-intent"
        );
        let status = host.instance_status(iid.as_str()).expect("status");
        assert_eq!(status.phase, InstancePhase::Running, "case=recovered-phase");
        assert!(status.has_live_runner, "case=recovered-runner");
        assert_eq!(
            host.handle_intent_method(&method, b"src/a.txt"),
            Some(IntentResult::Ok),
            "case=fs-read-after-recovery"
        );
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
        let factory = V1_1RunnerFactory::with_test_host(
            compiled,
            Box::new(move || -> Box<dyn ProcessHost> {
                Box::new(RecordingProcessHost::new(tx.clone()))
            }),
        );
        let app_package = AppPackage {
            app_id: manifest.id().to_owned(),
            package_id: package_id.to_string(),
            schema_version: 1,
            registry: Registry::new,
            runner_factory: Arc::new(factory),
            process_using: false,
            queries: Vec::new(),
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
    const ASYNC_RUNNER: &[u8] =
        include_bytes!("../../wasm-engine/fixtures/bin/async-runner.component.wasm");

    const V1_3_ASYNC_MANIFEST: &str = r#"
id = "dev.lattice.async"
version = "0.1.0"
api = "lattice:app@1.3.0"
instance_mode = "project"
runner = "wasm"
queries = ["last"]

[[capabilities]]
name = "fs"
resources = [
  { level = "project", target = "src", access = "read-write" },
]

[[capabilities]]
name = "net"
resources = [
  { level = "global", target = "127.0.0.1:443", access = "read-write" },
]
"#;

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one end-to-end scenario table through the real async runner fixture"
    )]
    fn v1_3_worker_wiring_runs_async_runner_through_app_host() {
        let root_dir = tempfile::tempdir().expect("project tempdir");
        let root = root_dir.path().canonicalize().expect("canonical root");
        std::fs::create_dir(root.join("src")).expect("mkdir");
        std::fs::write(root.join("src/a.txt"), b"hi").expect("write");
        std::fs::write(root.join("other.txt"), b"no").expect("write");
        let package = build_package(
            V1_3_ASYNC_MANIFEST,
            Some(ASYNC_RUNNER.to_vec()),
            b"viewer".to_vec(),
        )
        .expect("1.3 package builds");
        let id = package.id();
        let bytes = package.encode();
        let mut wiring = wiring();
        let (desired, _) = wiring.wire(&BTreeSet::from([id]), |_| Some(bytes.clone()));
        assert_eq!(desired.len(), 1, "case=wired");
        let project = ProjectId::new("11111111111111111111111111111111").expect("project");
        let mut host = AppHost::new().expect("host");
        host.set_project_folders(BTreeMap::from([(
            project.as_str().to_owned(),
            root.display().to_string(),
        )]));
        let mut incarnation = 0_u64;
        let outcomes = host.reconcile(&desired, BTreeSet::from([project.clone()]), &mut || {
            incarnation = incarnation.saturating_add(1);
            NonZeroU64::new(incarnation).expect("nonzero incarnation")
        });
        for (_, outcome) in &outcomes {
            assert!(outcome.is_ok(), "case=reconcile outcome={outcome:?}");
        }
        let iid = scoped_iid(InstanceMode::Project, "dev.lattice.async", Some(&project));
        assert_eq!(
            host.instance_status(iid.as_str()).expect("status").phase,
            InstancePhase::Running,
            "case=started"
        );
        let call = |action: &str| format!("app.dev.lattice.async.{}.{action}", iid.as_str());
        assert_eq!(
            host.handle_intent_method(&call("read_text"), b"src/a.txt"),
            Some(IntentResult::Ok),
            "case=fs-read"
        );
        assert_eq!(
            host.handle_app_call(&call("last"), b""),
            Some(b"hi".to_vec()),
            "case=query-last"
        );
        assert_eq!(
            host.handle_intent_method(&call("read_text"), b"other.txt"),
            Some(IntentResult::Ok),
            "case=fs-denied-intent"
        );
        assert_eq!(
            host.handle_app_call(&call("last"), b""),
            Some(b"err:denied".to_vec()),
            "case=fs-denied"
        );
        assert_eq!(
            host.handle_intent_method(&call("write_file"), b"src/out.txt\0hello\0"),
            Some(IntentResult::Ok),
            "case=fs-write-intent"
        );
        assert_eq!(
            std::fs::read(root.join("src/out.txt")).expect("written file"),
            b"hello",
            "case=fs-write"
        );
        assert_eq!(
            host.handle_intent_method(&call("net_echo"), b"127.0.0.1\09\0hello"),
            Some(IntentResult::Ok),
            "case=net-denied-intent"
        );
        assert_eq!(
            host.handle_app_call(&call("last"), b""),
            Some(b"err:denied".to_vec()),
            "case=net-denied"
        );
    }

    #[test]
    fn v1_3_missing_capability_declaration_fails_import_closed() {
        const WITHOUT_NET: &str = r#"
id = "dev.lattice.async"
version = "0.1.0"
api = "lattice:app@1.3.0"
instance_mode = "pane"
runner = "wasm"

[[capabilities]]
name = "fs"
resources = [
  { level = "project", target = "src", access = "read" },
]
"#;
        let package = build_package(WITHOUT_NET, Some(ASYNC_RUNNER.to_vec()), b"viewer".to_vec())
            .expect("package builds");
        let id = package.id();
        let bytes = package.encode();
        let mut wiring = wiring();
        let (desired, _) = wiring.wire(&BTreeSet::from([id]), |_| Some(bytes.clone()));
        assert_eq!(desired.len(), 1, "case=wired");
        let wired = wiring.wired.get(&id).expect("wired package");
        let error = wired
            .desired
            .runner_factory()
            .instantiate_runner()
            .err()
            .expect("ungranted net import must fail");
        assert_eq!(error.code(), "wasm_engine.forbidden_import");
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one end-to-end process transaction scenario over the async driver"
    )]
    fn v1_3_process_grants_wire_and_commit_spawn_through_driver() {
        const PROCESS_RUNNER: &[u8] =
            include_bytes!("../../wasm-engine/fixtures/bin/async-process-runner.component.wasm");
        const V1_3_PROCESS_MANIFEST: &str = r#"
id = "dev.lattice.asyncproc"
version = "0.1.0"
api = "lattice:app@1.3.0"
instance_mode = "pane"
runner = "wasm"

[[spawn]]
name = "shell"
argv = ["sh"]
"#;
        let package = build_package(
            V1_3_PROCESS_MANIFEST,
            Some(PROCESS_RUNNER.to_vec()),
            b"viewer".to_vec(),
        )
        .expect("package builds");
        let manifest = package.manifest().clone();
        let templates = super::host_templates(&manifest).expect("templates");
        let engine = lattice_wasm_engine::AsyncWasmEngine::new(EngineLimits::default())
            .expect("async engine");
        let (tx, rx) = sync_channel(64);
        let factory =
            crate::wiring_v1_3::wire(&engine, &manifest, PROCESS_RUNNER, templates, None, &[])
                .expect("process granted")
                .with_test_host(Box::new(move || {
                    Box::new(RecordingProcessHost::new(tx.clone()))
                }));
        let mut runner = factory.instantiate_runner().expect("instantiates");
        runner.init(b"").expect("init");
        assert_eq!(
            runner.state().expect("state"),
            b"\x03\x14async-process-runner"
        );
        runner.start_transaction_succeeded().expect("start tx");
        let _ = drain(&rx);
        assert_eq!(runner.intent("spawn", b""), Ok(()), "spawn intent");
        assert_eq!(
            runner.state().expect("state"),
            b"\x03\x14async-process-runner"
        );
        runner.finish_intent_transaction().expect("commit intent");
        let events = drain(&rx);
        assert_eq!(
            events.first(),
            Some(&RecordedProcessEvent::Begin(ProcessTransactionMode::Live)),
            "case=transaction-begins"
        );
        assert!(
            matches!(
                &events[1],
                RecordedProcessEvent::Commit(ops)
                    if ops.len() == 1
                        && matches!(&ops[0], RecordedProcessOp::Spawn { proc: p, template, .. } if p.proc() == 7 && template == "shell")
            ),
            "case=spawn-committed events={events:?}"
        );
        let response = runner.query("proc", b"").expect("query proc");
        assert_eq!(response, b"7:1");
        assert_eq!(
            runner.state().expect("state"),
            b"\x03\x14async-process-runner"
        );
        runner.finish_query_transaction().expect("finish query");
    }

    const RECOVERY_FAIL_RUNNER: &[u8] =
        include_bytes!("../../wasm-engine/fixtures/bin/async-recovery-fail-runner.component.wasm");

    const V1_3_RECOVERY_FAIL_MANIFEST: &str = r#"
id = "dev.lattice.asyncfail"
version = "0.1.0"
api = "lattice:app@1.3.0"
instance_mode = "project"
runner = "wasm"
"#;

    fn low_fuel_wiring() -> Wiring {
        let limits = EngineLimits {
            call_fuel: 100_000,
            call_time_ms: 1_000,
            ..EngineLimits::default()
        };
        Wiring::new(WasmEngine::new(limits).expect("engine")).expect("wiring")
    }

    fn start_project_instance(
        mut wiring: Wiring,
        manifest: &str,
        runner: &[u8],
        project: &ProjectId,
        root: &std::path::Path,
    ) -> (AppHost, InstanceId, String) {
        let package = build_package(manifest, Some(runner.to_vec()), b"viewer".to_vec())
            .expect("package builds");
        let id = package.id();
        let bytes = package.encode();
        let (desired, _) = wiring.wire(&BTreeSet::from([id]), |_| Some(bytes.clone()));
        assert_eq!(desired.len(), 1, "case=wired");
        let mut host = AppHost::new().expect("host");
        host.set_project_folders(BTreeMap::from([(
            project.as_str().to_owned(),
            root.display().to_string(),
        )]));
        let mut incarnation = 0_u64;
        let outcomes = host.reconcile(&desired, BTreeSet::from([project.clone()]), &mut || {
            incarnation = incarnation.saturating_add(1);
            NonZeroU64::new(incarnation).expect("nonzero incarnation")
        });
        for (_, outcome) in &outcomes {
            assert!(outcome.is_ok(), "case=reconcile outcome={outcome:?}");
        }
        let app_id = package.manifest().id().to_owned();
        let iid = scoped_iid(InstanceMode::Project, &app_id, Some(project));
        (host, iid, app_id)
    }

    #[test]
    fn v1_3_worker_recovers_after_trap_through_load_transaction() {
        let root_dir = tempfile::tempdir().expect("project tempdir");
        let root = root_dir.path().canonicalize().expect("canonical root");
        std::fs::create_dir(root.join("src")).expect("mkdir");
        std::fs::write(root.join("src/a.txt"), b"hi").expect("write");
        let project = ProjectId::new("11111111111111111111111111111111").expect("project");
        let (mut host, iid, _) = start_project_instance(
            low_fuel_wiring(),
            V1_3_ASYNC_MANIFEST,
            ASYNC_RUNNER,
            &project,
            &root,
        );
        assert_eq!(
            host.instance_status(iid.as_str()).expect("status").phase,
            InstancePhase::Running,
            "case=started"
        );
        let call = |action: &str| format!("app.dev.lattice.async.{}.{action}", iid.as_str());
        assert_eq!(
            host.handle_intent_method(&call("read_text"), b"src/a.txt"),
            Some(IntentResult::Ok),
            "case=before-trap"
        );
        assert_eq!(
            host.handle_app_call(&call("last"), b""),
            Some(b"hi".to_vec()),
            "case=before-trap-query"
        );
        assert_eq!(host.handle_intent_method(&call("loop"), b""), None);
        let status = host.instance_status(iid.as_str()).expect("status");
        assert_eq!(status.phase, InstancePhase::Running, "case=recovered-phase");
        assert!(status.has_live_runner, "case=recovered-runner");
        assert_eq!(status.failure_count, 0, "case=recovery-reset-count");
        assert_eq!(
            host.handle_intent_method(&call("read_text"), b"src/a.txt"),
            Some(IntentResult::Ok),
            "case=after-recovery"
        );
        assert_eq!(
            host.handle_app_call(&call("last"), b""),
            Some(b"hi".to_vec()),
            "case=after-recovery-query"
        );
    }

    #[test]
    fn v1_3_worker_failed_recovery_exhausts_failure_budget() {
        let root_dir = tempfile::tempdir().expect("project tempdir");
        let root = root_dir.path().canonicalize().expect("canonical root");
        let project = ProjectId::new("11111111111111111111111111111111").expect("project");
        let (mut host, iid, _) = start_project_instance(
            low_fuel_wiring(),
            V1_3_RECOVERY_FAIL_MANIFEST,
            RECOVERY_FAIL_RUNNER,
            &project,
            &root,
        );
        assert_eq!(
            host.instance_status(iid.as_str()).expect("status").phase,
            InstancePhase::Running,
            "case=started"
        );
        let method = format!("app.dev.lattice.asyncfail.{}.loop", iid.as_str());
        assert_eq!(host.handle_intent_method(&method, b""), None);
        let status = host.instance_status(iid.as_str()).expect("status");
        assert_eq!(status.phase, InstancePhase::Failed, "case=failed");
        assert!(!status.has_live_runner, "case=no-runner");
        assert_eq!(
            status.failure_count,
            lattice_wasm_runtime::MAX_CONSECUTIVE_RUNNER_FAILURES,
            "case=budget-exhausted"
        );
    }
}
