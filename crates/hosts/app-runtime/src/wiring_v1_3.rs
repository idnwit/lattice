//! Wiring of 1.3.0 async runners into the worker runtime.

use std::path::PathBuf;

use lattice_app_host::{RunnerContext, RunnerDriver, RunnerFactory};
use lattice_app_package::Manifest;
use lattice_proc_host::SpawnTemplate as HostSpawnTemplate;
use lattice_wasm_engine::{
    AsyncRunnerGrants, AsyncRunnerInstance, AsyncWasmEngine, CompiledAsyncRunner, ProcessHost,
    WasmEngineError,
};
use lattice_wasm_runtime::{CapabilityResource, ProcessEvent};

use crate::async_fs_provider::TokioFsProvider;
use crate::async_net_provider::TokioNetProvider;
use crate::async_policy::{PolicyFsHost, PolicyNetHost};
use crate::wiring::{DaemonWiring, build_process_host};

/// Runner factory for a compiled 1.3.0 async runner with its capability
/// ports and process host.
pub(super) struct V1_3RunnerFactory {
    compiled: CompiledAsyncRunner,
    templates: Vec<HostSpawnTemplate>,
    daemon: Option<DaemonWiring>,
    fs_resources: Vec<CapabilityResource>,
    net_resources: Vec<CapabilityResource>,
    fs_denied: Vec<PathBuf>,
    test_host: Option<Box<dyn Fn() -> Box<dyn ProcessHost> + Send + Sync>>,
}

pub(super) fn wire(
    engine: &AsyncWasmEngine,
    manifest: &Manifest,
    runner_bytes: &[u8],
    templates: Vec<HostSpawnTemplate>,
    daemon: Option<DaemonWiring>,
    fs_denied: &[PathBuf],
) -> Result<V1_3RunnerFactory, WasmEngineError> {
    let api = manifest.api_version();
    let fs_resources = capability_resources(manifest, "fs");
    let net_resources = capability_resources(manifest, "net");
    let grants = AsyncRunnerGrants::from_manifest(
        api.major,
        api.minor,
        manifest.spawn().len(),
        fs_resources.len(),
        net_resources.len(),
        true,
    );
    let compiled = engine.compile_runner_v1_3(runner_bytes, grants)?;
    Ok(V1_3RunnerFactory {
        compiled,
        templates,
        daemon,
        fs_resources,
        net_resources,
        fs_denied: fs_denied.to_vec(),
        test_host: None,
    })
}

fn capability_resources(manifest: &Manifest, name: &str) -> Vec<CapabilityResource> {
    manifest
        .capabilities()
        .iter()
        .filter(|capability| capability.name() == name)
        .flat_map(|capability| capability.resources().iter().cloned())
        .collect()
}

impl V1_3RunnerFactory {
    fn instantiate_with(
        &self,
        context: Option<&RunnerContext<'_>>,
    ) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| WasmEngineError::Engine)?;
        let process: Box<dyn ProcessHost> = match &self.test_host {
            Some(factory) => factory(),
            None => build_process_host(self.daemon.as_ref(), &self.templates, context)?,
        };
        let project_root = context
            .and_then(|context| context.project_root)
            .map(PathBuf::from);
        let fs = PolicyFsHost::new(
            TokioFsProvider::new(self.fs_denied.clone()),
            self.fs_resources.clone(),
            project_root.clone(),
        );
        let net = PolicyNetHost::new(
            TokioNetProvider::new(),
            self.net_resources.clone(),
            project_root.is_some(),
        );
        let instance = runtime.block_on(self.compiled.instantiate(process, fs, net))?;
        Ok(Box::new(V1_3RunnerDriver { instance, runtime }))
    }

    #[cfg(test)]
    pub(super) fn with_test_host(
        mut self,
        host: Box<dyn Fn() -> Box<dyn ProcessHost> + Send + Sync>,
    ) -> Self {
        self.test_host = Some(host);
        self
    }
}

impl RunnerFactory for V1_3RunnerFactory {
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

/// Adapts one live 1.3.0 async runner instance to the synchronous app-host
/// driver by driving its exports serially on one current-thread runtime.
struct V1_3RunnerDriver {
    instance: AsyncRunnerInstance,
    runtime: tokio::runtime::Runtime,
}

impl RunnerDriver for V1_3RunnerDriver {
    fn init(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        let Self { instance, runtime } = self;
        runtime.block_on(instance.init(params))
    }

    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        let Self { instance, runtime } = self;
        runtime.block_on(instance.load(state))
    }

    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), WasmEngineError> {
        let Self { instance, runtime } = self;
        runtime.block_on(instance.intent(method, payload))
    }

    fn state(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        let Self { instance, runtime } = self;
        runtime.block_on(instance.state())
    }

    fn start_transaction_succeeded(&mut self) -> Result<(), WasmEngineError> {
        self.instance.start_transaction_succeeded()
    }

    fn start_transaction_failed(&mut self) -> Result<(), WasmEngineError> {
        self.instance.start_transaction_failed()
    }

    fn finish_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.instance.finish_intent_transaction()
    }

    fn abort_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.instance.abort_intent_transaction()
    }

    fn init_replay(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        let Self { instance, runtime } = self;
        runtime.block_on(instance.init_replay(params))
    }

    fn process_event(&mut self, event: &ProcessEvent) -> Result<(), WasmEngineError> {
        let Self { instance, runtime } = self;
        runtime.block_on(instance.process_event(event))
    }

    fn state_delta(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        let Self { instance, runtime } = self;
        runtime.block_on(instance.state_delta())
    }

    fn query(&mut self, method: &str, payload: &[u8]) -> Result<Vec<u8>, WasmEngineError> {
        let Self { instance, runtime } = self;
        runtime.block_on(instance.query(method, payload))
    }

    fn finish_process_event_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.instance.finish_process_event_transaction()
    }

    fn abort_process_event_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.instance.abort_process_event_transaction()
    }

    fn finish_query_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.instance.finish_query_transaction()
    }

    fn abort_query_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.instance.abort_query_transaction()
    }

    fn take_finish_committed(&mut self) -> bool {
        self.instance.take_finish_committed()
    }

    fn is_dead(&self) -> bool {
        self.instance.is_dead()
    }
}
