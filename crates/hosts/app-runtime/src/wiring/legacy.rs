//! Synchronous 1.1 and 1.2 runner factories and drivers.

use std::path::PathBuf;

use lattice_app_host::{RunnerContext, RunnerDriver, RunnerFactory};
use lattice_app_package::ResourcePrefix;
use lattice_proc_host::SpawnTemplate as HostSpawnTemplate;
use lattice_wasm_engine::{
    ClosureFsReadHost, CompiledRunnerV1_1, CompiledRunnerV1_2, ProcessHost, RunnerInstanceV1_1,
    RunnerInstanceV1_2, WasmEngineError,
};

use super::process::{DaemonWiring, build_process_host};
use crate::fs_host::ProjectFsHost;

/// Runner factory for a compiled 1.1.0 runner with its process host port.
pub(super) struct V1_1RunnerFactory {
    compiled: CompiledRunnerV1_1,
    templates: Vec<HostSpawnTemplate>,
    daemon: Option<DaemonWiring>,
    test_host: Option<Box<dyn Fn() -> Box<dyn ProcessHost> + Send + Sync>>,
}

impl V1_1RunnerFactory {
    pub(super) fn with_daemon(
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
    pub(super) fn with_test_host(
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
        let host = build_process_host(self.daemon.as_ref(), &self.templates, context)?;
        let instance = self.compiled.instantiate(host)?;
        Ok(Box::new(V1_1RunnerDriver(instance)))
    }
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

/// Runner factory for a compiled 1.2.0 runner with its process and FS ports.
pub(super) struct V1_2RunnerFactory {
    compiled: CompiledRunnerV1_2,
    templates: Vec<HostSpawnTemplate>,
    daemon: Option<DaemonWiring>,
    fs_resources: Vec<ResourcePrefix>,
    fs_denied: Vec<PathBuf>,
}

impl V1_2RunnerFactory {
    pub(super) fn new(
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
