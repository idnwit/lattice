use lattice_wasm_runtime::{
    Action, RenderEnv, ViewerExport, ViewerInvocationOrder, validate_actions, validate_guest_error,
    validate_handle_event_bytes, validate_render_env, validate_state_bytes,
};
use std::sync::Arc;

use wasmtime::Store;
use wasmtime::component::{Component, Linker};

use crate::bindings::viewer_bindings;
use crate::engine::SharedEngine;
use crate::error::WasmEngineError;
use crate::limits::EngineLimits;
use crate::store::{HostState, arm_invocation, classify_instantiation_error, new_store};

/// One compiled viewer component validated against the v1 viewer world.
///
/// Wrong-world protection is structural: this type exists only for bytes
/// that passed viewer-world import and export inspection, and it
/// instantiates only viewer instances.
pub struct CompiledViewer {
    shared: Arc<SharedEngine>,
    limits: EngineLimits,
    component: Component,
}

impl std::fmt::Debug for CompiledViewer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CompiledViewer(..)")
    }
}

impl CompiledViewer {
    pub(crate) fn new(
        shared: Arc<SharedEngine>,
        limits: EngineLimits,
        component: Component,
    ) -> Self {
        Self {
            shared,
            limits,
            component,
        }
    }

    /// Instantiates one viewer component instance with an empty linker.
    ///
    /// v1 grants no capability imports (WR-20), so the linker stays empty.
    /// Exact export shapes were already validated before this artifact was
    /// created. Failures here are runtime instantiation failures, never
    /// wrong-world evidence: start traps and resource exhaustion map to
    /// `trap`, while engine or adapter invariant failures map to
    /// `wasm_engine.engine`.
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::Trap`] for instantiation-time guest trap or
    /// resource exhaustion, or [`WasmEngineError::Engine`] for store setup,
    /// engine, or adapter invariant failure.
    pub fn instantiate(&self) -> Result<ViewerInstance, WasmEngineError> {
        let linker = Linker::new(&self.shared.engine);
        let mut store = new_store(&self.shared.engine, self.limits)?;
        let bindings = viewer_bindings::Viewer::instantiate(&mut store, &self.component, &linker)
            .map_err(classify_instantiation_error)?;
        Ok(ViewerInstance {
            _shared: self.shared.clone(),
            store,
            bindings,
            order: ViewerInvocationOrder::new(),
            limits: self.limits,
            dead: false,
        })
    }
}

/// One live viewer component instance.
///
/// The instance is a single-owner object: every invocation takes `&mut
/// self`, which makes concurrent or re-entrant invocation impossible in
/// safe Rust. The sans-IO [`ViewerInvocationOrder`] guard enforces strict
/// serialization (WR-33) and initial `load` completion before `render` or
/// `handle` (WR-34). A trap or a contract-violating output marks the
/// instance dead; a guest app-error never does.
pub struct ViewerInstance {
    store: Store<HostState>,
    bindings: viewer_bindings::Viewer,
    order: ViewerInvocationOrder,
    limits: EngineLimits,
    dead: bool,
    // Keeps the immutable engine and its epoch ticker alive independently
    // of both the facade and the compiled artifact. Declared last so field
    // drop order keeps enforcement alive until the store is gone.
    _shared: Arc<SharedEngine>,
}

impl std::fmt::Debug for ViewerInstance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewerInstance")
            .field(
                "initial_load_completed",
                &self.order.initial_load_completed(),
            )
            .field("dead", &self.dead)
            .finish_non_exhaustive()
    }
}

impl ViewerInstance {
    /// Whether the instance is dead and refuses further calls.
    pub const fn is_dead(&self) -> bool {
        self.dead
    }

    /// Whether initial viewer `load` has completed with any result.
    pub const fn initial_load_completed(&self) -> bool {
        self.order.initial_load_completed()
    }

    /// Invokes viewer `load` with bounded validated committed state bytes.
    ///
    /// # Errors
    ///
    /// Input contract failure, `app-error`, `trap`, or `invalid-encoding`.
    pub fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_state_bytes(state)?;
        self.order.begin(ViewerExport::Load)?;
        self.arm()?;
        let result = self.bindings.call_load(&mut self.store, state);
        match result {
            Err(_) => Err(self.fail_dead(WasmEngineError::Trap)),
            Ok(Ok(())) => {
                self.order.finish_ok(ViewerExport::Load)?;
                Ok(())
            }
            Ok(Err(guest_error)) => match validate_guest_error(&guest_error) {
                Ok(()) => {
                    self.order.finish_err(ViewerExport::Load)?;
                    Err(WasmEngineError::AppError(guest_error))
                }
                Err(_) => Err(self.fail_dead(WasmEngineError::InvalidEncoding)),
            },
        }
    }

    /// Invokes viewer `render` with a validated render environment and
    /// returns the raw tree bytes.
    ///
    /// The tree bytes are deliberately not validated here: oversized,
    /// malformed, or incompatible render output follows the VE-29 two-phase
    /// gate of the view-tree encoding spec (WR-60), not ABI
    /// `invalid-encoding`. The caller owns that gate.
    ///
    /// # Errors
    ///
    /// Input contract failure, `trap`, or `invalid-encoding`.
    pub fn render(&mut self, env: &RenderEnv) -> Result<Vec<u8>, WasmEngineError> {
        self.check_alive()?;
        validate_render_env(env)?;
        self.order.begin(ViewerExport::Render)?;
        self.arm()?;
        let generated = viewer_bindings::RenderEnv {
            instance: env.instance.clone(),
            project: env.project.clone(),
            focused_instance: env.focused_instance.clone(),
            focused_project: env.focused_project.clone(),
        };
        let result = self.bindings.call_render(&mut self.store, &generated);
        match result {
            Err(_) => Err(self.fail_dead(WasmEngineError::Trap)),
            Ok(tree) => {
                self.order.finish_ok(ViewerExport::Render)?;
                Ok(tree)
            }
        }
    }

    /// Invokes viewer `handle` with bounded input-event bytes and returns
    /// the validated action list.
    ///
    /// # Errors
    ///
    /// Input contract failure, `app-error`, `trap`, or `invalid-encoding`.
    pub fn handle(&mut self, event: &[u8]) -> Result<Vec<Action>, WasmEngineError> {
        self.check_alive()?;
        validate_handle_event_bytes(event)?;
        self.order.begin(ViewerExport::Handle)?;
        self.arm()?;
        let result = self.bindings.call_handle(&mut self.store, event);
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

    /// Maps one invocation outcome after a trap or contract-violating
    /// output: the instance dies and the error class is returned.
    fn fail_dead(&mut self, error: WasmEngineError) -> WasmEngineError {
        self.dead = true;
        error
    }
}
