//! Invocation exports of one live 1.3.0 viewer instance.

use lattice_wasm_runtime::WasmRuntimeError;
use lattice_wasm_runtime::{
    Action, RenderEnv, ViewerExport, validate_action_segment, validate_actions,
    validate_guest_error, validate_handle_event_bytes, validate_query_response,
    validate_render_env, validate_state_bytes,
};

use super::ViewerInstanceV1_3;
use super::viewer_bindings_v1_3;
use crate::error::WasmEngineError;
use crate::store::{CallKind, with_call_kind};

impl ViewerInstanceV1_3 {
    /// Invokes 1.3.0 viewer `load` with bounded committed state bytes.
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

    /// Invokes 1.3.0 viewer `render` and returns raw tree bytes.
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
        let generated = viewer_bindings_v1_3::RenderEnv {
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

    /// Invokes 1.3.0 viewer `handle` with bounded input-event bytes.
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

    /// Invokes 1.3.0 viewer `settings-changed` (ST-39, WR-63).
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

    /// Invokes 1.3.0 viewer `query-result` for a delivered or failed query.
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
}
