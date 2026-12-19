//! Wiring of 1.3.0 async runners into the worker runtime.

use std::path::PathBuf;
use std::sync::Arc;

use lattice_app_host::{RunnerContext, RunnerDriver, RunnerFactory};
use lattice_app_package::Manifest;
use lattice_proc_host::SpawnTemplate as HostSpawnTemplate;
use lattice_wasm_engine::{
    AsyncRunnerGrants, AsyncWasmEngine, CompiledAsyncRunner, ProcessHost, WasmEngineError,
};
use lattice_wasm_runtime::{CapabilityResource, ProcessEvent, TimerGrant, TimerPolicy};

use crate::async_fs_provider::TokioFsProvider;
use crate::async_net_provider::TokioNetProvider;
use crate::async_policy::{PolicyFsHost, PolicyNetHost};
use crate::async_timer_provider::TokioTimerPort;
use crate::wiring::{DaemonWiring, build_process_host};

mod thread;
use self::thread::{Hook, RunnerThread};

/// Runner factory for a compiled 1.3.0 or 1.4.0 async runner with its
/// capability ports and process host.
pub(super) struct V1_3RunnerFactory {
    compiled: Arc<CompiledAsyncRunner>,
    templates: Vec<HostSpawnTemplate>,
    daemon: Option<DaemonWiring>,
    fs_resources: Vec<CapabilityResource>,
    net_resources: Vec<CapabilityResource>,
    timer_policy: Option<TimerPolicy>,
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
    let timer_policy = manifest.timer_policy();
    let grants = AsyncRunnerGrants::from_manifest_v1_4(
        api.major,
        api.minor,
        manifest.spawn().len(),
        fs_resources.len(),
        net_resources.len(),
        timer_policy.is_some(),
        true,
    );
    let compiled = if manifest.uses_v1_4_layout() {
        engine.compile_runner_v1_4(runner_bytes, grants)?
    } else {
        engine.compile_runner_v1_3(runner_bytes, grants)?
    };
    Ok(V1_3RunnerFactory {
        compiled: Arc::new(compiled),
        templates,
        daemon,
        fs_resources,
        net_resources,
        timer_policy,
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
        let (timer, timer_grant) = match self.timer_policy {
            Some(policy) if self.compiled.is_v1_4() => (
                Some(Arc::new(TokioTimerPort::new()) as Arc<dyn lattice_wasm_runtime::TimerPort>),
                Some(TimerGrant::new(policy)),
            ),
            _ => (None, None),
        };
        let thread = RunnerThread::spawn(
            Arc::clone(&self.compiled),
            process,
            fs,
            net,
            timer,
            timer_grant,
        )?;
        Ok(Box::new(V1_3RunnerDriver { thread }))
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
/// driver by sending serialized operations to its dedicated runner thread.
struct V1_3RunnerDriver {
    thread: RunnerThread,
}

impl RunnerDriver for V1_3RunnerDriver {
    fn init(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        self.thread.init(params)
    }

    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        self.thread.load(state)
    }

    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), WasmEngineError> {
        self.thread.intent(method, payload)
    }

    fn tick(&mut self) -> Result<(), WasmEngineError> {
        self.thread.tick()
    }

    fn state(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        self.thread.state()
    }

    fn start_transaction_succeeded(&mut self) -> Result<(), WasmEngineError> {
        self.thread.hook(Hook::StartSucceeded)
    }

    fn start_transaction_failed(&mut self) -> Result<(), WasmEngineError> {
        self.thread.hook(Hook::StartFailed)
    }

    fn finish_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.thread.hook(Hook::FinishIntent)
    }

    fn abort_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.thread.hook(Hook::AbortIntent)
    }

    fn finish_tick_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.thread.hook(Hook::FinishTick)
    }

    fn abort_tick_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.thread.hook(Hook::AbortTick)
    }

    fn init_replay(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        self.thread.init_replay(params)
    }

    fn process_event(&mut self, event: &ProcessEvent) -> Result<(), WasmEngineError> {
        self.thread.process_event(event)
    }

    fn state_delta(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        self.thread.state_delta()
    }

    fn query(&mut self, method: &str, payload: &[u8]) -> Result<Vec<u8>, WasmEngineError> {
        self.thread.query(method, payload)
    }

    fn finish_process_event_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.thread.hook(Hook::FinishProcessEvent)
    }

    fn abort_process_event_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.thread.hook(Hook::AbortProcessEvent)
    }

    fn finish_query_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.thread.hook(Hook::FinishQuery)
    }

    fn abort_query_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.thread.hook(Hook::AbortQuery)
    }

    fn take_finish_committed(&mut self) -> bool {
        self.thread.take_finish_committed()
    }

    fn is_dead(&self) -> bool {
        self.thread.is_dead()
    }
}
