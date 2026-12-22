use std::sync::Arc;

use lattice_wasm_runtime::{
    Action, RenderEnv, ViewerExport, ViewerInvocationOrder, validate_action_segment,
    validate_actions, validate_guest_error, validate_handle_event_bytes, validate_query_response,
    validate_render_env, validate_state_bytes,
};
use wasmtime::Store;
use wasmtime::component::{Component, HasSelf, Linker};

use crate::bindings::viewer_bindings_v1_2;
use crate::engine::SharedEngine;
use crate::error::WasmEngineError;
use crate::host::{ViewerGrants, ViewerHost};
use crate::limits::EngineLimits;
use crate::store::{
    CallKind, HostPorts, HostState, arm_invocation, classify_instantiation_error,
    new_store_with_v1_2, with_call_kind,
};
use lattice_wasm_runtime::WasmRuntimeError;

/// One compiled viewer component validated against the 1.2.0 viewer world.
pub struct CompiledViewerV1_2 {
    shared: Arc<SharedEngine>,
    limits: EngineLimits,
    component: Component,
    grants: ViewerGrants,
}

impl std::fmt::Debug for CompiledViewerV1_2 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CompiledViewerV1_2(..)")
    }
}

impl CompiledViewerV1_2 {
    pub(crate) fn new(
        shared: Arc<SharedEngine>,
        limits: EngineLimits,
        component: Component,
        grants: ViewerGrants,
    ) -> Self {
        Self {
            shared,
            limits,
            component,
            grants,
        }
    }

    /// The grants of this compiled artifact.
    pub const fn grants(&self) -> ViewerGrants {
        self.grants
    }

    /// Instantiates one 1.2.0 viewer with its injected host port.
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::Trap`] for start traps or resource exhaustion, or
    /// [`WasmEngineError::Engine`] for store or linker invariant failures.
    pub fn instantiate<H: ViewerHost + 'static>(
        &self,
        host: H,
    ) -> Result<ViewerInstanceV1_2, WasmEngineError> {
        let mut linker = Linker::new(&self.shared.engine);
        let ports = HostPorts {
            process: None,
            viewer: Some(Box::new(host)),
            fs: None,
        };
        let mut store = new_store_with_v1_2(&self.shared.engine, self.limits, ports)?;
        add_viewer_linker(&mut linker, self.grants)?;
        let bindings =
            viewer_bindings_v1_2::Viewer::instantiate(&mut store, &self.component, &linker)
                .map_err(classify_instantiation_error)?;
        Ok(ViewerInstanceV1_2 {
            _shared: self.shared.clone(),
            store,
            bindings,
            order: ViewerInvocationOrder::new(),
            limits: self.limits,
            dead: false,
        })
    }
}

fn add_viewer_linker(
    linker: &mut Linker<HostState>,
    grants: ViewerGrants,
) -> Result<(), WasmEngineError> {
    use viewer_bindings_v1_2::lattice::app;
    if grants.allows_settings() {
        app::settings_host::add_to_linker::<HostState, HasSelf<HostState>>(linker, |state| state)
            .map_err(|_| WasmEngineError::Engine)?;
    }
    if grants.allows_effects() {
        app::effects_host::add_to_linker::<HostState, HasSelf<HostState>>(linker, |state| state)
            .map_err(|_| WasmEngineError::Engine)?;
    }
    if grants.allows_query() {
        app::query_host::add_to_linker::<HostState, HasSelf<HostState>>(linker, |state| state)
            .map_err(|_| WasmEngineError::Engine)?;
    }
    Ok(())
}

/// One live 1.2.0 viewer component instance.
pub struct ViewerInstanceV1_2 {
    store: Store<HostState>,
    bindings: viewer_bindings_v1_2::Viewer,
    order: ViewerInvocationOrder,
    limits: EngineLimits,
    dead: bool,
    _shared: Arc<SharedEngine>,
}

impl std::fmt::Debug for ViewerInstanceV1_2 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewerInstanceV1_2")
            .field(
                "initial_load_completed",
                &self.order.initial_load_completed(),
            )
            .field("dead", &self.dead)
            .finish_non_exhaustive()
    }
}

impl ViewerInstanceV1_2 {
    /// Whether the instance is dead and refuses further calls.
    pub const fn is_dead(&self) -> bool {
        self.dead
    }

    /// Whether initial viewer `load` has completed with any result.
    pub const fn initial_load_completed(&self) -> bool {
        self.order.initial_load_completed()
    }

    /// Whether one queued query is waiting for a delivered result (WH-67).
    pub fn query_pending(&self) -> bool {
        self.store.data().pending_query.is_some()
    }

    /// The method segment of the pending query, when one exists.
    pub fn pending_query_method(&self) -> Option<&str> {
        self.store
            .data()
            .pending_query
            .as_ref()
            .map(|query| query.method.as_str())
    }

    /// The pending query method and payload bytes, when one exists (WH-67).
    pub fn pending_query(&self) -> Option<(&str, &[u8])> {
        self.store
            .data()
            .pending_query
            .as_ref()
            .map(|query| (query.method.as_str(), query.payload.as_slice()))
    }

    /// Replaces the host's cached settings snapshot bytes (ST-39).
    ///
    /// Returns whether the canonical snapshot bytes changed and were applied.
    pub fn replace_settings_snapshot(&mut self, snapshot: Vec<u8>) -> bool {
        if self.dead {
            return false;
        }
        self.store
            .data_mut()
            .viewer_host
            .as_mut()
            .is_some_and(|host| host.replace_settings_snapshot(snapshot))
    }

    /// Invokes 1.2.0 viewer `load` with bounded committed state bytes.
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_state_bytes(state)?;
        self.order.begin(ViewerExport::Load)?;
        self.arm()?;
        self.store.data_mut().snapshot_failed = false;
        let result = with_call_kind(
            &mut self.store,
            CallKind::Viewer(ViewerExport::Load),
            |store| self.bindings.call_load(store, state),
        );
        let snapshot_failed = self.store.data_mut().take_snapshot_failed();
        self.complete_unit_snapshot(ViewerExport::Load, result, snapshot_failed)
    }

    /// Invokes 1.2.0 viewer `render` and returns raw tree bytes.
    ///
    /// # Errors
    ///
    /// Contract or trap failure; render bytes follow the caller's VE-29 gate.
    pub fn render(&mut self, env: &RenderEnv) -> Result<Vec<u8>, WasmEngineError> {
        self.check_alive()?;
        validate_render_env(env)?;
        self.order.begin(ViewerExport::Render)?;
        self.arm()?;
        self.store.data_mut().snapshot_failed = false;
        let generated = viewer_bindings_v1_2::RenderEnv {
            instance: env.instance.clone(),
            project: env.project.clone(),
            focused_instance: env.focused_instance.clone(),
            focused_project: env.focused_project.clone(),
        };
        let result = with_call_kind(
            &mut self.store,
            CallKind::Viewer(ViewerExport::Render),
            |store| self.bindings.call_render(store, &generated),
        );
        let snapshot_failed = self.store.data_mut().take_snapshot_failed();
        if snapshot_failed {
            if result.is_err() {
                return Err(self.fail_dead(WasmEngineError::Trap));
            }
            self.order.finish_err(ViewerExport::Render)?;
            return Err(self.fail_dead(WasmEngineError::InvalidEncoding));
        }
        match result {
            Err(_) => Err(self.fail_dead(WasmEngineError::Trap)),
            Ok(tree) => {
                self.order.finish_ok(ViewerExport::Render)?;
                Ok(tree)
            }
        }
    }

    /// Invokes 1.2.0 viewer `handle` with bounded input-event bytes.
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub fn handle(&mut self, event: &[u8]) -> Result<Vec<Action>, WasmEngineError> {
        self.check_alive()?;
        validate_handle_event_bytes(event)?;
        self.order.begin(ViewerExport::Handle)?;
        self.arm()?;
        self.store.data_mut().snapshot_failed = false;
        let result = with_call_kind(
            &mut self.store,
            CallKind::Viewer(ViewerExport::Handle),
            |store| self.bindings.call_handle(store, event),
        );
        let snapshot_failed = self.store.data_mut().take_snapshot_failed();
        if snapshot_failed {
            if result.is_err() {
                return Err(self.fail_dead(WasmEngineError::Trap));
            }
            self.order.finish_err(ViewerExport::Handle)?;
            return Err(self.fail_dead(WasmEngineError::InvalidEncoding));
        }
        match result {
            Err(_) => Err(self.fail_dead(WasmEngineError::Trap)),
            Ok(Err(guest_error)) => match validate_guest_error(&guest_error) {
                Ok(()) => {
                    self.order.finish_err(ViewerExport::Handle)?;
                    Err(WasmEngineError::AppError(guest_error))
                }
                Err(_) => Err(self.fail_dead(WasmEngineError::InvalidEncoding)),
            },
            Ok(Ok(actions)) => {
                let actions = actions
                    .into_iter()
                    .map(|action| Action {
                        method: action.method,
                        payload: action.payload,
                    })
                    .collect::<Vec<_>>();
                match validate_actions(&actions) {
                    Ok(()) => {
                        self.order.finish_ok(ViewerExport::Handle)?;
                        Ok(actions)
                    }
                    Err(_) => Err(self.fail_dead(WasmEngineError::InvalidEncoding)),
                }
            }
        }
    }

    /// Invokes 1.2.0 viewer `settings-changed` (ST-39, WR-63).
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub fn settings_changed(&mut self) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        self.order.begin(ViewerExport::SettingsChanged)?;
        self.arm()?;
        self.store.data_mut().snapshot_failed = false;
        let result = with_call_kind(
            &mut self.store,
            CallKind::Viewer(ViewerExport::SettingsChanged),
            |store| self.bindings.call_settings_changed(store),
        );
        let snapshot_failed = self.store.data_mut().take_snapshot_failed();
        self.complete_unit_snapshot(ViewerExport::SettingsChanged, result, snapshot_failed)
    }

    /// Invokes 1.2.0 viewer `query-result` for a delivered or failed query.
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub fn query_result(
        &mut self,
        method: &str,
        response: Option<&[u8]>,
    ) -> Result<(), WasmEngineError> {
        if self.dead {
            self.store.data_mut().pending_query = None;
            return Err(WasmEngineError::Dead);
        }
        if let Err(error) = self.validate_query_result(method, response) {
            self.store.data_mut().pending_query = None;
            return Err(error);
        }
        if let Err(error) = self.order.begin(ViewerExport::QueryResult) {
            self.store.data_mut().pending_query = None;
            return Err(error.into());
        }
        if let Err(error) = self.arm() {
            self.store.data_mut().pending_query = None;
            return Err(error);
        }
        self.store.data_mut().snapshot_failed = false;
        // The delivered query is done, so `query-result` may queue the next.
        self.store.data_mut().pending_query = None;
        let result = with_call_kind(
            &mut self.store,
            CallKind::Viewer(ViewerExport::QueryResult),
            |store| self.bindings.call_query_result(store, method, response),
        );
        let snapshot_failed = self.store.data_mut().take_snapshot_failed();
        self.complete_unit_snapshot(ViewerExport::QueryResult, result, snapshot_failed)
    }

    fn validate_query_result(
        &self,
        method: &str,
        response: Option<&[u8]>,
    ) -> Result<(), WasmEngineError> {
        validate_action_segment(method)?;
        if let Some(bytes) = response {
            validate_query_response(bytes)?;
        }
        if self
            .store
            .data()
            .pending_query
            .as_ref()
            .map(|query| query.method.as_str())
            != Some(method)
        {
            return Err(WasmEngineError::Contract(
                WasmRuntimeError::QueryResultMismatch,
            ));
        }
        Ok(())
    }

    fn check_alive(&self) -> Result<(), WasmEngineError> {
        if self.dead {
            Err(WasmEngineError::Dead)
        } else {
            Ok(())
        }
    }

    fn arm(&mut self) -> Result<(), WasmEngineError> {
        arm_invocation(&mut self.store, self.limits)
    }

    fn fail_dead(&mut self, error: WasmEngineError) -> WasmEngineError {
        self.dead = true;
        error
    }

    fn complete_unit_snapshot(
        &mut self,
        export: ViewerExport,
        result: Result<Result<(), String>, wasmtime::Error>,
        snapshot_failed: bool,
    ) -> Result<(), WasmEngineError> {
        if !snapshot_failed {
            return self.complete_unit(export, result);
        }
        if result.is_err() {
            return Err(self.fail_dead(WasmEngineError::Trap));
        }
        self.order.finish_err(export)?;
        Err(self.fail_dead(WasmEngineError::InvalidEncoding))
    }

    fn complete_unit(
        &mut self,
        export: ViewerExport,
        result: Result<Result<(), String>, wasmtime::Error>,
    ) -> Result<(), WasmEngineError> {
        match result {
            Err(_) => Err(self.fail_dead(WasmEngineError::Trap)),
            Ok(Ok(())) => {
                self.order.finish_ok(export)?;
                Ok(())
            }
            Ok(Err(guest_error)) => match validate_guest_error(&guest_error) {
                Ok(()) => {
                    self.order.finish_err(export)?;
                    Err(WasmEngineError::AppError(guest_error))
                }
                Err(_) => Err(self.fail_dead(WasmEngineError::InvalidEncoding)),
            },
        }
    }
}
