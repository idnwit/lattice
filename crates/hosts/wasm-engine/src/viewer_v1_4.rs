use std::sync::Arc;

use lattice_wasm_runtime::{ViewerExport, ViewerInvocationOrder, validate_guest_error};
use wasmtime::Store;
use wasmtime::component::{Component, HasSelf, Linker};

mod invocations;

use crate::bindings::viewer_bindings_v1_4;
use crate::engine::SharedEngine;
use crate::error::WasmEngineError;
use crate::host::{ViewerGrants, ViewerHost};
use crate::limits::EngineLimits;
use crate::store::{
    HostPorts, HostState, arm_invocation, classify_instantiation_error, new_store_with_v1_3,
};

/// One compiled viewer component validated against the 1.4.0 viewer world.
pub struct CompiledViewerV1_4 {
    shared: Arc<SharedEngine>,
    limits: EngineLimits,
    component: Component,
    grants: ViewerGrants,
}

impl std::fmt::Debug for CompiledViewerV1_4 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CompiledViewerV1_4(..)")
    }
}

impl CompiledViewerV1_4 {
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

    /// Instantiates one 1.4.0 viewer with its injected host port.
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::Trap`] for start traps or resource exhaustion, or
    /// [`WasmEngineError::Engine`] for store or linker invariant failures.
    pub fn instantiate<H: ViewerHost + 'static>(
        &self,
        host: H,
    ) -> Result<ViewerInstanceV1_4, WasmEngineError> {
        let mut linker = Linker::new(&self.shared.engine);
        let ports = HostPorts {
            process: None,
            viewer: Some(Box::new(host)),
            fs: None,
        };
        let mut store = new_store_with_v1_3(&self.shared.engine, self.limits, ports)?;
        add_viewer_linker(&mut linker, self.grants)?;
        let bindings =
            viewer_bindings_v1_4::Viewer::instantiate(&mut store, &self.component, &linker)
                .map_err(classify_instantiation_error)?;
        Ok(ViewerInstanceV1_4 {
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
    use viewer_bindings_v1_4::lattice::app;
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

/// One live 1.4.0 viewer component instance.
pub struct ViewerInstanceV1_4 {
    store: Store<HostState>,
    bindings: viewer_bindings_v1_4::Viewer,
    order: ViewerInvocationOrder,
    limits: EngineLimits,
    dead: bool,
    _shared: Arc<SharedEngine>,
}

impl std::fmt::Debug for ViewerInstanceV1_4 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewerInstanceV1_4")
            .field(
                "initial_load_completed",
                &self.order.initial_load_completed(),
            )
            .field("dead", &self.dead)
            .finish_non_exhaustive()
    }
}

impl ViewerInstanceV1_4 {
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

#[cfg(test)]
mod tests {
    use super::{CompiledViewerV1_4, ViewerInstanceV1_4};

    #[test]
    fn v1_4_viewer_accessors_match_v1_3_surface() {
        let _ = CompiledViewerV1_4::grants;
        let _ = ViewerInstanceV1_4::initial_load_completed;
        let _ = ViewerInstanceV1_4::query_pending;
        let _ = ViewerInstanceV1_4::pending_query_method;
    }
}
