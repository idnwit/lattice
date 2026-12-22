use std::sync::Arc;

use lattice_input_events::{InputEventRecord, encode_event, validate_event};
use lattice_sync_replica::{Replica, ReplicaInput, ReplicaOutput, ResumePoint};
use lattice_sync_state::encode_node;
use lattice_view_tree::{TreeDecode, ViewTree, decode_tree, diff_trees};
use lattice_wasm_engine::WasmEngineError;
use lattice_wasm_runtime::{
    MAX_VIEWER_TRAPS, RenderEnv, parse_app_intent_method, validate_render_env,
};
use lattice_workspace::InstanceId;

use crate::error::{DeckBridgeError, InputError};
use crate::outcome::{AppIntent, AppQuery, RenderOutcome, StateRefresh, ViewerUnavailable};
use crate::viewer::{ViewerDriver, ViewerFactory};

mod v1_1;

/// Synchronous deck-side owner of one instance replica and logical viewer.
///
/// All methods are synchronous and deterministic for the order in which the
/// caller supplies inputs. Replica transport outputs are exposed unchanged;
/// this type deliberately does not open or drive RPC channels.
pub struct DeckBridge {
    app_id: String,
    pub(crate) iid: InstanceId,
    replica: Replica,
    pub(crate) viewer_factory: Arc<dyn ViewerFactory>,
    viewer: Option<Box<dyn ViewerDriver>>,
    baseline: Option<ViewTree>,
    loaded_position: Option<ResumePoint>,
    failed_load_position: Option<ResumePoint>,
    viewer_ready: bool,
    render_pending: bool,
    viewer_trap_count: u32,
    /// Logical viewer instance generation, bumped whenever the underlying
    /// WASM viewer instance is created or dropped. In-flight queries are
    /// bound to it so stale replies never touch a recreated viewer.
    viewer_generation: u64,
    /// The last pending query surfaced to the caller, until the driver
    /// clears or replaces it (WH-67, WH-68).
    surfaced_query: Option<AppQuery>,
    /// Viewer generation that surfaced `surfaced_query`; replies bound to
    /// another generation are dropped without touching the current viewer.
    surfaced_query_generation: Option<u64>,
    /// Settings snapshot replacement requested before or during this
    /// logical viewer's life; applied to each fresh instance (ST-39).
    pending_settings_snapshot: Option<Vec<u8>>,
}

impl DeckBridge {
    /// Creates one per-instance bridge.
    ///
    /// The replica is owned as supplied, including any durable confirmed
    /// state it already carries. The viewer is instantiated lazily when a
    /// committed state position first requires `load`.
    ///
    /// # Errors
    ///
    /// [`DeckBridgeError::InvalidIdentity`] when `app_id` and `iid` cannot
    /// form a valid PM-7 method prefix.
    pub fn new(
        app_id: &str,
        iid: InstanceId,
        replica: Replica,
        viewer_factory: Arc<dyn ViewerFactory>,
    ) -> Result<Self, DeckBridgeError> {
        validate_identity(app_id, &iid)?;
        Ok(Self {
            app_id: app_id.to_owned(),
            iid,
            replica,
            viewer_factory,
            viewer: None,
            baseline: None,
            loaded_position: None,
            failed_load_position: None,
            viewer_ready: false,
            render_pending: false,
            viewer_trap_count: 0,
            viewer_generation: 0,
            surfaced_query: None,
            surfaced_query_generation: None,
            pending_settings_snapshot: None,
        })
    }

    /// Replaces the replica after a terminal `ReplicaOutput::Failed`.
    ///
    /// The viewer, reconciliation baseline, and trap count are preserved
    /// (VT-31, WR-56). Loaded and failed positions are cleared so the next
    /// committed position of the new replica is reloaded into the live viewer.
    pub fn replace_replica(&mut self, replica: Replica) {
        self.replica = replica;
        self.loaded_position = None;
        self.failed_load_position = None;
        self.viewer_ready = false;
        self.render_pending = true;
    }

    /// Application id of this instance's viewer identity.
    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    /// Whether the viewer may render something new since the last render.
    ///
    /// Set by any load, `handle`, `query-result`, or settings change; cleared
    /// by [`Self::render`]. Hosts must render when this is true.
    pub const fn render_pending(&self) -> bool {
        self.render_pending
    }

    /// Feeds one replica input without interpreting transport outcomes.
    pub fn handle_replica_input(&mut self, input: ReplicaInput) {
        self.replica.handle(input);
    }

    /// Pulls the next replica host action, including `Reset` and `Failed`.
    pub fn poll_replica_output(&mut self) -> Option<ReplicaOutput> {
        self.replica.poll_output()
    }

    /// The embedded replica, exposed for phase and resume-point inspection.
    pub const fn replica(&self) -> &Replica {
        &self.replica
    }

    /// Current accepted reconciliation baseline, when one exists.
    pub const fn baseline(&self) -> Option<&ViewTree> {
        self.baseline.as_ref()
    }

    /// Whether current committed state is loaded in a live viewer.
    pub const fn viewer_ready(&self) -> bool {
        self.viewer_ready
    }

    /// Cumulative trap count of this logical viewer component instance.
    pub const fn viewer_trap_count(&self) -> u32 {
        self.viewer_trap_count
    }

    /// Loads state when the committed incarnation/watermark position changed.
    ///
    /// An unchanged successful position never reloads. A failed position is
    /// not retried automatically; later committed state or explicit
    /// [`Self::recover_viewer`] is the recovery boundary.
    pub fn refresh_state(&mut self) -> StateRefresh {
        let Some(position) = self.committed_position() else {
            return StateRefresh::NoCommittedState;
        };
        if self.loaded_position == Some(position) {
            return StateRefresh::Unchanged { position };
        }
        if self.failed_load_position == Some(position) {
            return StateRefresh::LoadRetrySuppressed { position };
        }
        self.load_committed(position)
    }

    /// Explicitly recreates the viewer and reloads current committed state.
    ///
    /// This is a host-controlled recovery action, not an automatic retry. It
    /// preserves the reconciliation baseline because VT-31 assigns that
    /// baseline to the logical per-instance viewer, not to one WASM instance.
    pub fn recover_viewer(&mut self) -> StateRefresh {
        let Some(position) = self.committed_position() else {
            return StateRefresh::NoCommittedState;
        };
        self.loaded_position = None;
        if self.viewer_trap_count >= MAX_VIEWER_TRAPS {
            return StateRefresh::TrapBudgetExhausted { position };
        }
        self.invalidate_viewer();
        self.failed_load_position = None;
        self.load_committed(position)
    }

    /// Renders the current committed state with one deck-local environment.
    ///
    /// The VE-29 gate owns render bytes: accepted trees diff and update the
    /// baseline, incompatible trees clear it, and malformed trees preserve it.
    ///
    /// # Errors
    ///
    /// [`DeckBridgeError::InvalidRenderEnv`] for contract-invalid focus or
    /// instance references, or [`DeckBridgeError::Reconcile`] when accepted
    /// trees unexpectedly fail reconciliation validation.
    pub fn render(&mut self, env: &RenderEnv) -> Result<RenderOutcome, DeckBridgeError> {
        validate_render_env(env).map_err(DeckBridgeError::InvalidRenderEnv)?;
        let refresh = self.refresh_state();
        self.render_pending = false;
        if !self.viewer_ready {
            return Ok(RenderOutcome::Unavailable {
                reason: unavailable_after(refresh),
            });
        }
        let Some(viewer) = self.viewer.as_mut() else {
            return Ok(RenderOutcome::Unavailable {
                reason: ViewerUnavailable::ViewerNotReady,
            });
        };
        let bytes = match viewer.render(env) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.retire_after_error(&error);
                return Ok(RenderOutcome::RenderFailed { error });
            }
        };
        self.reconcile_rendered(&bytes)
    }

    /// Delivers one typed input event and maps returned actions to intents.
    ///
    /// The event is validated before encoding, so malformed host input never
    /// reaches the viewer. Viewer action order and payload bytes are preserved.
    ///
    /// # Errors
    ///
    /// [`InputError::InvalidEvent`], [`InputError::ViewerUnavailable`], or
    /// [`InputError::Viewer`].
    pub fn handle_input(&mut self, input: &InputEventRecord) -> Result<Vec<AppIntent>, InputError> {
        validate_event(input).map_err(InputError::InvalidEvent)?;
        let encoded = encode_event(input);
        let refresh = self.refresh_state();
        if !self.viewer_ready {
            return Err(InputError::ViewerUnavailable(unavailable_after(refresh)));
        }
        let Some(viewer) = self.viewer.as_mut() else {
            return Err(InputError::ViewerUnavailable(
                ViewerUnavailable::ViewerNotReady,
            ));
        };
        let actions = match viewer.handle(&encoded) {
            Ok(actions) => actions,
            Err(error) => {
                self.retire_after_error(&error);
                return Err(InputError::Viewer(error));
            }
        };
        // `handle` may change viewer-local state, such as a scroll position.
        self.render_pending = true;
        Ok(actions
            .into_iter()
            .map(|action| {
                AppIntent::new(
                    format!("app.{}.{}.{}", self.app_id, self.iid, action.method),
                    action.payload,
                )
            })
            .collect())
    }

    fn committed_position(&self) -> Option<ResumePoint> {
        if self.replica.incarnation() == 0 {
            return None;
        }
        self.replica.state()?;
        Some(self.replica.resume_point())
    }

    fn load_committed(&mut self, position: ResumePoint) -> StateRefresh {
        // A load in progress or failed invalidates any previously loaded position.
        self.loaded_position = None;
        let Some(state) = self.replica.state().map(encode_node) else {
            return StateRefresh::NoCommittedState;
        };
        if let Err(failure) = self.ensure_viewer() {
            self.failed_load_position = Some(position);
            return match failure {
                EnsureFailure::Instantiation(error) => {
                    StateRefresh::InstantiationFailed { position, error }
                }
                EnsureFailure::TrapBudgetExhausted => {
                    StateRefresh::TrapBudgetExhausted { position }
                }
            };
        }
        let loaded = {
            let Some(viewer) = self.viewer.as_mut() else {
                self.failed_load_position = Some(position);
                return StateRefresh::InstantiationFailed {
                    position,
                    error: WasmEngineError::Engine,
                };
            };
            match viewer.load(&state) {
                Ok(()) => viewer.settings_changed(),
                Err(error) => Err(error),
            }
        };
        match loaded {
            Ok(()) => {
                self.loaded_position = Some(position);
                self.failed_load_position = None;
                self.viewer_ready = true;
                self.render_pending = true;
                StateRefresh::Loaded { position }
            }
            Err(error) => {
                self.viewer_ready = false;
                self.failed_load_position = Some(position);
                self.retire_after_error(&error);
                StateRefresh::LoadFailed { position, error }
            }
        }
    }

    fn ensure_viewer(&mut self) -> Result<(), EnsureFailure> {
        if self.viewer.as_ref().is_some_and(|viewer| !viewer.is_dead()) {
            return Ok(());
        }
        self.invalidate_viewer();
        if self.viewer_trap_count >= MAX_VIEWER_TRAPS {
            return Err(EnsureFailure::TrapBudgetExhausted);
        }
        match self.viewer_factory.instantiate_viewer() {
            Ok(mut viewer) => {
                if let Some(snapshot) = &self.pending_settings_snapshot {
                    // A fresh host starts from the factory snapshot; the
                    // replacement is delivered by settings-changed after
                    // load (ST-39), so the changed flag is not needed here.
                    let _changed = viewer.replace_settings_snapshot(snapshot.clone());
                }
                self.viewer = Some(viewer);
                self.viewer_generation = self.viewer_generation.saturating_add(1);
                self.surfaced_query = None;
                self.surfaced_query_generation = None;
                Ok(())
            }
            Err(error) => {
                self.note_trap(&error);
                Err(EnsureFailure::Instantiation(error))
            }
        }
    }

    fn retire_after_error(&mut self, error: &WasmEngineError) {
        self.note_trap(error);
        if matches!(
            error,
            WasmEngineError::Trap
                | WasmEngineError::InvalidEncoding
                | WasmEngineError::Dead
                | WasmEngineError::Engine
        ) || self.viewer.as_ref().is_some_and(|viewer| viewer.is_dead())
        {
            self.invalidate_viewer();
        }
    }

    fn note_trap(&mut self, error: &WasmEngineError) {
        if matches!(error, WasmEngineError::Trap) {
            self.viewer_trap_count = self.viewer_trap_count.saturating_add(1);
        }
    }

    fn reconcile_rendered(&mut self, bytes: &[u8]) -> Result<RenderOutcome, DeckBridgeError> {
        match decode_tree(bytes) {
            TreeDecode::Accepted(tree) => {
                let diff = diff_trees(self.baseline.as_ref(), &tree)
                    .map_err(DeckBridgeError::Reconcile)?;
                self.baseline = Some(tree);
                Ok(RenderOutcome::Accepted { diff })
            }
            TreeDecode::Incompatible { vocabulary_version } => {
                self.baseline = None;
                Ok(RenderOutcome::Incompatible { vocabulary_version })
            }
            TreeDecode::Malformed(error) => Ok(RenderOutcome::Malformed { error }),
        }
    }
}

fn validate_identity(app_id: &str, iid: &InstanceId) -> Result<(), DeckBridgeError> {
    let probe = format!("app.{app_id}.{iid}.a");
    parse_app_intent_method(&probe).map_err(DeckBridgeError::InvalidIdentity)?;
    Ok(())
}

fn unavailable_after(refresh: StateRefresh) -> ViewerUnavailable {
    match refresh {
        StateRefresh::NoCommittedState => ViewerUnavailable::NoCommittedState,
        StateRefresh::LoadRetrySuppressed { .. } => ViewerUnavailable::LoadRetrySuppressed,
        StateRefresh::LoadFailed { error, .. } => ViewerUnavailable::LoadFailed(error),
        StateRefresh::InstantiationFailed { error, .. } => {
            ViewerUnavailable::InstantiationFailed(error)
        }
        StateRefresh::TrapBudgetExhausted { .. } => ViewerUnavailable::TrapBudgetExhausted,
        StateRefresh::Unchanged { .. } | StateRefresh::Loaded { .. } => {
            ViewerUnavailable::ViewerNotReady
        }
    }
}

enum EnsureFailure {
    Instantiation(WasmEngineError),
    TrapBudgetExhausted,
}
