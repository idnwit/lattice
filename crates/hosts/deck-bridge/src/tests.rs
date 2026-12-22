use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, mpsc::TryRecvError};

use lattice_app_package::SettingsSnapshot;
use lattice_input_events::{InputEvent, InputEventRecord, encode_event};
use lattice_sync_replica::{Replica, ReplicaConfig, ReplicaInput, ReplicaOutput};
use lattice_sync_state::{Node, Registry, encode_node};
use lattice_sync_wire::{SyncMessage, encode_message};
use lattice_view_tree::{DiffOp, Tone, ViewNode, ViewTree, Widget, encode_tree};
use lattice_wasm_engine::WasmEngineError;
use lattice_wasm_runtime::{
    Action, EffectCall, MAX_EFFECT_PAYLOAD_BYTES, MAX_QUERY_RESPONSE_BYTES,
    MAX_SETTINGS_SNAPSHOT_BYTES, MAX_VIEWER_TRAPS, NotifyEffect, RenderEnv, WasmRuntimeError,
    encode_notify, encode_string,
};
use lattice_workspace::InstanceId;

use crate::{
    DeckBridge, DeckBridgeError, DeckViewerHost, EffectDispatcher, EffectOrigin,
    HostedViewerFactory, InputError, QueryResultError, RenderOutcome, StateRefresh,
    UnavailableEffects, ViewerDriver, ViewerFactory, ViewerUnavailable,
};

const SNAPSHOT_OLD: &[u8] = &[0];
const SNAPSHOT_NEW: &[u8] = &[1, 1, b'a', 5];

fn snapshot_bytes() -> Vec<u8> {
    SettingsSnapshot::from_defaults(&[])
        .expect("empty settings snapshot")
        .encode()
}

struct RecordingEffects {
    calls: SyncSender<EffectCall>,
    error: Option<String>,
}

impl EffectDispatcher for RecordingEffects {
    fn dispatch(&self, _origin: Option<&EffectOrigin>, effect: EffectCall) -> Result<(), String> {
        self.calls
            .try_send(effect)
            .expect("test effect receiver remains alive");
        match &self.error {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }
}

fn recording_effects() -> (Arc<RecordingEffects>, Receiver<EffectCall>) {
    let (tx, rx) = sync_channel(16);
    (
        Arc::new(RecordingEffects {
            calls: tx,
            error: None,
        }),
        rx,
    )
}

const IID_TEXT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const APP_ID: &str = "test.app";

#[derive(Clone, Debug, PartialEq, Eq)]
enum Observed {
    Instantiated,
    Load(Vec<u8>),
    SettingsChanged,
    Render,
    Handle(Vec<u8>),
    QueryResult {
        method: String,
        response: Option<Vec<u8>>,
    },
    SnapshotReplaced(Vec<u8>),
}

#[derive(Clone)]
struct ScriptedViewer {
    events: SyncSender<Observed>,
    loads: VecDeque<Result<(), WasmEngineError>>,
    renders: VecDeque<Result<Vec<u8>, WasmEngineError>>,
    handles: VecDeque<Result<Vec<Action>, WasmEngineError>>,
    settings: VecDeque<Result<(), WasmEngineError>>,
    query_results: VecDeque<Result<(), WasmEngineError>>,
    pending_query: Option<(String, Vec<u8>)>,
    snapshot: Vec<u8>,
    v1_1: bool,
    dead: bool,
}

impl ScriptedViewer {
    fn new(events: SyncSender<Observed>) -> Self {
        Self {
            events,
            loads: VecDeque::new(),
            renders: VecDeque::new(),
            handles: VecDeque::new(),
            settings: VecDeque::new(),
            query_results: VecDeque::new(),
            pending_query: None,
            snapshot: Vec::new(),
            v1_1: false,
            dead: false,
        }
    }

    fn v1_1(mut self) -> Self {
        self.v1_1 = true;
        self
    }

    fn with_settings(mut self, results: Vec<Result<(), WasmEngineError>>) -> Self {
        self.v1_1 = true;
        self.settings = VecDeque::from(results);
        self
    }

    fn with_query_results(mut self, results: Vec<Result<(), WasmEngineError>>) -> Self {
        self.v1_1 = true;
        self.query_results = VecDeque::from(results);
        self
    }

    fn with_pending_query(mut self, method: &str, payload: &[u8]) -> Self {
        self.v1_1 = true;
        self.pending_query = Some((method.to_owned(), payload.to_vec()));
        self
    }

    fn with_snapshot(mut self, snapshot: &[u8]) -> Self {
        self.v1_1 = true;
        self.snapshot = snapshot.to_vec();
        self
    }

    fn with_loads(mut self, results: Vec<Result<(), WasmEngineError>>) -> Self {
        self.loads = VecDeque::from(results);
        self
    }

    fn with_renders(mut self, results: Vec<Result<Vec<u8>, WasmEngineError>>) -> Self {
        self.renders = VecDeque::from(results);
        self
    }

    fn with_handles(mut self, results: Vec<Result<Vec<Action>, WasmEngineError>>) -> Self {
        self.handles = VecDeque::from(results);
        self
    }

    fn observe(&self, event: Observed) {
        self.events
            .send(event)
            .expect("test observation receiver remains alive");
    }

    fn fail_if_deadly(&mut self, error: &WasmEngineError) {
        if matches!(
            error,
            WasmEngineError::Trap | WasmEngineError::InvalidEncoding | WasmEngineError::Dead
        ) {
            self.dead = true;
        }
    }
}

impl ViewerDriver for ScriptedViewer {
    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        self.observe(Observed::Load(state.to_vec()));
        if self.dead {
            return Err(WasmEngineError::Dead);
        }
        let result = self.loads.pop_front().unwrap_or(Ok(()));
        if let Err(error) = &result {
            self.fail_if_deadly(error);
        }
        result
    }

    fn render(&mut self, _env: &RenderEnv) -> Result<Vec<u8>, WasmEngineError> {
        self.observe(Observed::Render);
        if self.dead {
            return Err(WasmEngineError::Dead);
        }
        let result = self
            .renders
            .pop_front()
            .unwrap_or_else(|| Ok(render_bytes("default")));
        if let Err(error) = &result {
            self.fail_if_deadly(error);
        }
        result
    }

    fn handle(&mut self, event: &[u8]) -> Result<Vec<Action>, WasmEngineError> {
        self.observe(Observed::Handle(event.to_vec()));
        if self.dead {
            return Err(WasmEngineError::Dead);
        }
        let result = self.handles.pop_front().unwrap_or(Ok(Vec::new()));
        if let Err(error) = &result {
            self.fail_if_deadly(error);
        }
        result
    }

    fn is_dead(&self) -> bool {
        self.dead
    }

    fn settings_changed(&mut self) -> Result<(), WasmEngineError> {
        if self.v1_1 {
            self.observe(Observed::SettingsChanged);
        }
        if self.dead {
            return Err(WasmEngineError::Dead);
        }
        let result = self.settings.pop_front().unwrap_or(Ok(()));
        if let Err(error) = &result {
            self.fail_if_deadly(error);
        }
        result
    }

    fn pending_query(&self) -> Option<(String, Vec<u8>)> {
        self.pending_query.clone()
    }

    fn query_result(
        &mut self,
        method: &str,
        response: Option<&[u8]>,
    ) -> Result<(), WasmEngineError> {
        if self.v1_1 {
            self.observe(Observed::QueryResult {
                method: method.to_owned(),
                response: response.map(<[u8]>::to_vec),
            });
        }
        if self.dead {
            return Err(WasmEngineError::Dead);
        }
        let result = self.query_results.pop_front().unwrap_or(Ok(()));
        self.pending_query = None;
        if let Err(error) = &result {
            self.fail_if_deadly(error);
        }
        result
    }

    fn replace_settings_snapshot(&mut self, snapshot: Vec<u8>) -> bool {
        if !self.v1_1 || snapshot == self.snapshot || snapshot.len() > MAX_SETTINGS_SNAPSHOT_BYTES {
            return false;
        }
        self.snapshot = snapshot;
        if self.v1_1 {
            self.observe(Observed::SnapshotReplaced(self.snapshot.clone()));
        }
        true
    }
}

struct ScriptedFactory {
    events: SyncSender<Observed>,
    instances: Receiver<ScriptedViewer>,
}

impl ViewerFactory for ScriptedFactory {
    fn instantiate_viewer(&self) -> Result<Box<dyn ViewerDriver>, WasmEngineError> {
        self.events
            .send(Observed::Instantiated)
            .expect("test observation receiver remains alive");
        let viewer = match self.instances.try_recv() {
            Ok(viewer) => viewer,
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => {
                return Err(WasmEngineError::Engine);
            }
        };
        Ok(Box::new(viewer))
    }
}

fn scripted_factory(events: SyncSender<Observed>, viewers: Vec<ScriptedViewer>) -> ScriptedFactory {
    let (instances_tx, instances) = sync_channel(viewers.len().max(1));
    for viewer in viewers {
        instances_tx
            .send(viewer)
            .expect("scripted viewer queue accepts test fixtures");
    }
    ScriptedFactory { events, instances }
}

fn drain_events(events: &Receiver<Observed>) -> Vec<Observed> {
    let mut drained = Vec::new();
    while let Ok(event) = events.try_recv() {
        drained.push(event);
    }
    drained
}

fn iid() -> InstanceId {
    InstanceId::new(IID_TEXT).expect("constant iid is valid ID-25")
}

fn replica_config() -> ReplicaConfig {
    ReplicaConfig {
        stream: format!("/instances/{IID_TEXT}/state"),
        schema_version: 1,
        registry: Registry::new(),
    }
}

fn state(text: &str) -> Node {
    Node::Map(BTreeMap::from([("value".to_owned(), Node::string(text))]))
}

fn committed_replica(text: &str) -> Replica {
    Replica::with_confirmed(replica_config(), state(text), 1, 0)
        .expect("simple map state validates with the empty registry")
}

#[expect(
    clippy::arc_with_non_send_sync,
    reason = "DeckBridge is synchronous single-owner state and this test factory never crosses threads"
)]
fn bridge_with(
    replica: Replica,
    factory: ScriptedFactory,
) -> Result<DeckBridge, crate::DeckBridgeError> {
    DeckBridge::new(APP_ID, iid(), replica, Arc::new(factory))
}

fn render_env() -> RenderEnv {
    RenderEnv {
        instance: IID_TEXT.to_owned(),
        project: None,
        focused_instance: Some(IID_TEXT.to_owned()),
        focused_project: None,
    }
}

fn tree(label: &str) -> ViewTree {
    ViewTree {
        vocabulary_version: 0,
        nodes: vec![
            ViewNode {
                key: "root".to_owned(),
                parent: None,
                widget: Widget::Column { gap: 1, grow: true },
            },
            ViewNode {
                key: "label".to_owned(),
                parent: Some("root".to_owned()),
                widget: Widget::Text {
                    text: label.to_owned(),
                    tone: Tone::Default,
                },
            },
        ],
    }
}

fn render_bytes(label: &str) -> Vec<u8> {
    encode_tree(&tree(label))
}

fn feed_snapshot(bridge: &mut DeckBridge, seq: u64, incarnation: u64, text: &str) {
    bridge.handle_replica_input(ReplicaInput::ChannelOpened);
    let frame = encode_message(&SyncMessage::Snapshot {
        seq,
        incarnation,
        payload: encode_node(&state(text)),
    });
    bridge.handle_replica_input(ReplicaInput::Frame(frame));
}

fn load_events(bytes: &[u8]) -> Vec<Observed> {
    vec![Observed::Instantiated, Observed::Load(bytes.to_vec())]
}

#[test]
fn error_codes_are_stable_for_host_reporting() {
    assert_eq!(
        DeckBridgeError::InvalidIdentity(lattice_wasm_runtime::WasmRuntimeError::InvalidWireMethod)
            .code(),
        "wasm_runtime.invalid_wire_method"
    );
    assert_eq!(
        InputError::ViewerUnavailable(ViewerUnavailable::NoCommittedState).code(),
        "deck_bridge.no_committed_state"
    );
    assert_eq!(
        ViewerUnavailable::TrapBudgetExhausted.code(),
        "deck_bridge.viewer_trap_budget_exhausted"
    );
    assert_eq!(
        QueryResultError::Unavailable(ViewerUnavailable::ViewerNotReady).code(),
        "deck_bridge.viewer_not_ready"
    );
    assert_eq!(
        QueryResultError::Viewer(WasmEngineError::Trap).code(),
        "trap"
    );
}

#[test]
fn accepted_tree_diffs_and_updates_baseline() {
    let (events_tx, events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone())
        .with_renders(vec![Ok(render_bytes("one")), Ok(render_bytes("two"))]);
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");

    let first = bridge.render(&render_env()).expect("render env is valid");
    assert!(
        matches!(first, RenderOutcome::Accepted { ref diff } if !diff.ops.is_empty()),
        "case=first-accepted outcome={first:?}"
    );
    assert_eq!(bridge.baseline(), Some(&tree("one")), "case=first-baseline");

    let second = bridge.render(&render_env()).expect("render env is valid");
    let RenderOutcome::Accepted { diff } = second else {
        panic!("case=second-accepted outcome={second:?}");
    };
    assert!(
        diff.ops.contains(&DiffOp::UpdateNode {
            key: "label".to_owned(),
            widget: Widget::Text {
                text: "two".to_owned(),
                tone: Tone::Default,
            },
        }),
        "case=update-diff diff={diff:?}"
    );
    assert_eq!(
        bridge.baseline(),
        Some(&tree("two")),
        "case=second-baseline"
    );
    assert!(drain_events(&events).len() >= 2, "case=viewer-invoked");
}

#[test]
fn incompatible_tree_clears_baseline_and_next_accept_starts_empty() {
    let (events_tx, _events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone()).with_renders(vec![
        Ok(render_bytes("one")),
        Ok(vec![2]),
        Ok(render_bytes("two")),
    ]);
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");
    bridge.render(&render_env()).expect("first render valid");
    assert!(bridge.baseline().is_some(), "case=baseline-present");

    let incompatible = bridge.render(&render_env()).expect("second render valid");
    assert_eq!(
        incompatible,
        RenderOutcome::Incompatible {
            vocabulary_version: 2
        },
        "case=incompatible-placeholder"
    );
    assert_eq!(bridge.baseline(), None, "case=baseline-cleared");

    let accepted = bridge.render(&render_env()).expect("third render valid");
    let RenderOutcome::Accepted { diff } = accepted else {
        panic!("case=accepted-after-incompatible outcome={accepted:?}");
    };
    let creates = diff
        .ops
        .iter()
        .filter(|op| matches!(op, DiffOp::CreateNode { .. }))
        .count();
    assert_eq!(creates, tree("two").nodes.len(), "case=diff-from-empty");
    assert!(
        diff.ops.iter().all(|op| !matches!(
            op,
            DiffOp::DestroySubtree { .. }
                | DiffOp::RecreateSubtree { .. }
                | DiffOp::UpdateNode { .. }
        )),
        "case=no-stale-baseline-ops diff={diff:?}"
    );
}

#[test]
fn malformed_tree_is_discarded_and_preserves_prior_baseline() {
    let (events_tx, _events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone())
        .with_renders(vec![Ok(render_bytes("stable")), Ok(Vec::new())]);
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");
    bridge.render(&render_env()).expect("first render valid");

    let malformed = bridge.render(&render_env()).expect("second render valid");
    assert!(
        matches!(malformed, RenderOutcome::Malformed { .. }),
        "case=malformed outcome={malformed:?}"
    );
    assert_eq!(
        bridge.baseline(),
        Some(&tree("stable")),
        "case=prior-baseline-preserved"
    );
}

#[test]
fn incarnation_or_watermark_change_reloads_and_unchanged_position_does_not() {
    let (events_tx, events) = sync_channel(32);
    let viewer = ScriptedViewer::new(events_tx.clone());
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge =
        bridge_with(committed_replica("zero"), factory).expect("valid bridge identity constructs");
    let initial_bytes = encode_node(&state("zero"));

    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::Loaded { .. }
    ));
    assert_eq!(
        drain_events(&events),
        load_events(&initial_bytes),
        "case=initial-load"
    );

    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::Unchanged { .. }
    ));
    assert!(drain_events(&events).is_empty(), "case=unchanged-no-reload");

    feed_snapshot(&mut bridge, 1, 1, "one");
    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::Loaded { .. }
    ));
    assert_eq!(
        drain_events(&events),
        vec![Observed::Load(encode_node(&state("one")))],
        "case=watermark-reload"
    );

    feed_snapshot(&mut bridge, 0, 2, "restarted");
    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::Loaded { .. }
    ));
    assert_eq!(
        drain_events(&events),
        vec![Observed::Load(encode_node(&state("restarted")))],
        "case=incarnation-reload"
    );

    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::Unchanged { .. }
    ));
    assert!(drain_events(&events).is_empty(), "case=still-unchanged");
}

#[test]
fn failed_load_is_not_retried_for_the_identical_position() {
    let (events_tx, events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone()).with_loads(vec![
        Err(WasmEngineError::AppError("bad state".to_owned())),
        Ok(()),
    ]);
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge =
        bridge_with(committed_replica("zero"), factory).expect("valid bridge identity constructs");

    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::LoadFailed { .. }
    ));
    assert_eq!(drain_events(&events).len(), 2, "case=one-load-attempt");
    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::LoadRetrySuppressed { .. }
    ));
    assert!(drain_events(&events).is_empty(), "case=no-identical-retry");

    feed_snapshot(&mut bridge, 1, 1, "one");
    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::Loaded { .. }
    ));
    assert_eq!(
        drain_events(&events),
        vec![Observed::Load(encode_node(&state("one")))],
        "case=later-state-loads-in-live-viewer"
    );
}

#[test]
fn input_event_is_canonical_and_actions_map_in_order_with_raw_payloads() {
    let (events_tx, events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone()).with_handles(vec![Ok(vec![
        Action {
            method: "increment".to_owned(),
            payload: Vec::new(),
        },
        Action {
            method: "set_note".to_owned(),
            payload: vec![9, 1, 0, 255],
        },
    ])]);
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge =
        bridge_with(committed_replica("zero"), factory).expect("valid bridge identity constructs");
    let input = InputEventRecord {
        key: "note-input".to_owned(),
        event: InputEvent::Submit {
            text: "hello".to_owned(),
        },
    };

    let intents = bridge.handle_input(&input).expect("input reaches viewer");
    assert_eq!(intents.len(), 2, "case=action-count");
    assert_eq!(
        intents[0].method(),
        format!("app.{APP_ID}.{IID_TEXT}.increment"),
        "case=first-full-method"
    );
    assert_eq!(intents[0].payload(), b"", "case=first-raw-payload");
    assert_eq!(
        intents[1].method(),
        format!("app.{APP_ID}.{IID_TEXT}.set_note"),
        "case=second-full-method"
    );
    assert_eq!(
        intents[1].payload(),
        [9, 1, 0, 255],
        "case=second-raw-payload"
    );
    assert!(
        drain_events(&events).contains(&Observed::Handle(encode_event(&input))),
        "case=canonical-event-bytes"
    );
}

#[test]
fn invalid_input_is_dropped_before_viewer_invocation() {
    let (events_tx, events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone());
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge =
        bridge_with(committed_replica("zero"), factory).expect("valid bridge identity constructs");
    let input = InputEventRecord {
        key: String::new(),
        event: InputEvent::Press,
    };

    let error = bridge
        .handle_input(&input)
        .expect_err("empty key rejects before delivery");
    assert!(matches!(error, InputError::InvalidEvent(_)));
    assert!(
        !drain_events(&events)
            .iter()
            .any(|event| matches!(event, Observed::Handle(_))),
        "case=no-handle-invocation"
    );
}

#[test]
fn replica_reset_output_is_not_hidden_and_does_not_clear_view_baseline() {
    let (events_tx, _events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone());
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge =
        bridge_with(committed_replica("zero"), factory).expect("valid bridge identity constructs");
    bridge.render(&render_env()).expect("render valid");
    let baseline = bridge.baseline().cloned();

    bridge.handle_replica_input(ReplicaInput::ChannelOpened);
    assert!(
        matches!(
            bridge.poll_replica_output(),
            Some(ReplicaOutput::Send(SyncMessage::Hello { .. }))
        ),
        "case=hello-first"
    );
    bridge.handle_replica_input(ReplicaInput::Frame(vec![0xff]));
    assert_eq!(
        bridge.poll_replica_output(),
        Some(ReplicaOutput::Reset),
        "case=reset-passthrough"
    );
    assert_eq!(
        bridge.baseline(),
        baseline.as_ref(),
        "case=transport-reset-preserves-view-baseline"
    );
}

fn assert_unavailable_input(bridge: &mut DeckBridge, events: &Receiver<Observed>) {
    let input = InputEventRecord {
        key: "button".to_owned(),
        event: InputEvent::Press,
    };
    let error = bridge
        .handle_input(&input)
        .expect_err("dead logical viewer refuses input");
    assert!(matches!(
        error,
        InputError::ViewerUnavailable(ViewerUnavailable::ViewerNotReady)
    ));
    assert!(
        !drain_events(events)
            .iter()
            .any(|event| matches!(event, Observed::Handle(_))),
        "case=input-not-delivered"
    );
}

fn assert_explicit_recovery(bridge: &mut DeckBridge, events: &Receiver<Observed>) {
    assert!(matches!(
        bridge.recover_viewer(),
        StateRefresh::Loaded { .. }
    ));
    assert_eq!(
        drain_events(events),
        vec![
            Observed::Instantiated,
            Observed::Load(encode_node(&state("zero")))
        ],
        "case=explicit-recovery-reloads-current-state"
    );
    assert!(matches!(
        bridge
            .render(&render_env())
            .expect("recovered render valid"),
        RenderOutcome::Accepted { .. }
    ));
}

#[test]
fn render_trap_retires_viewer_and_explicit_recovery_reloads_same_state_once() {
    let (events_tx, events) = sync_channel(32);
    let trapping =
        ScriptedViewer::new(events_tx.clone()).with_renders(vec![Err(WasmEngineError::Trap)]);
    let healthy = ScriptedViewer::new(events_tx.clone());
    let factory = scripted_factory(events_tx, vec![trapping, healthy]);
    let mut bridge =
        bridge_with(committed_replica("zero"), factory).expect("valid bridge identity constructs");

    let failed = bridge
        .render(&render_env())
        .expect("render outcome, not host error");
    assert!(
        matches!(
            failed,
            RenderOutcome::RenderFailed {
                error: WasmEngineError::Trap
            }
        ),
        "case=render-trap outcome={failed:?}"
    );
    assert_eq!(bridge.viewer_trap_count(), 1, "case=trap-count");
    assert!(!bridge.viewer_ready(), "case=viewer-not-ready");
    assert_eq!(
        drain_events(&events).len(),
        3,
        "case=instantiate-load-render"
    );

    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::Unchanged { .. }
    ));
    assert!(
        drain_events(&events).is_empty(),
        "case=dead-viewer-not-autoretried-for-unchanged-state"
    );
    assert_unavailable_input(&mut bridge, &events);
    assert_explicit_recovery(&mut bridge, &events);
}

#[test]
fn render_pending_tracks_loads_until_render_including_input_triggered_loads() {
    let (events_tx, _events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone()).with_renders(vec![Ok(render_bytes("one"))]);
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge =
        bridge_with(committed_replica("zero"), factory).expect("valid bridge identity constructs");

    assert!(!bridge.render_pending(), "case=no-load-yet");
    feed_snapshot(&mut bridge, 1, 1, "one");
    let input = InputEventRecord {
        key: "note-input".to_owned(),
        event: InputEvent::Submit {
            text: "hello".to_owned(),
        },
    };
    assert!(bridge.handle_input(&input).is_ok(), "case=input-delivered");
    assert!(
        bridge.render_pending(),
        "case=input-triggered-load-requires-render"
    );
    let outcome = bridge.render(&render_env()).expect("valid render env");
    assert!(matches!(outcome, RenderOutcome::Accepted { .. }));
    assert!(!bridge.render_pending(), "case=render-clears-pending");
}

#[test]
fn failed_recovery_clears_loaded_position_so_same_position_reports_suppression_not_unchanged() {
    let (events_tx, _events) = sync_channel(16);
    let first = ScriptedViewer::new(events_tx.clone()).with_loads(vec![Ok(())]);
    let second = ScriptedViewer::new(events_tx.clone())
        .with_loads(vec![Err(WasmEngineError::AppError("bad".to_owned()))]);
    let factory = scripted_factory(events_tx.clone(), vec![first, second]);
    let mut bridge =
        bridge_with(committed_replica("zero"), factory).expect("valid bridge identity constructs");

    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::Loaded { .. }
    ));
    assert!(matches!(
        bridge.recover_viewer(),
        StateRefresh::LoadFailed { .. }
    ));
    assert!(
        matches!(
            bridge.refresh_state(),
            StateRefresh::LoadRetrySuppressed { .. }
        ),
        "case=failed-position-not-reported-as-unchanged"
    );
    assert!(!bridge.viewer_ready());
}

#[test]
fn replace_replica_keeps_viewer_and_baseline_and_reloads_new_position() {
    let (events_tx, events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone())
        .with_loads(vec![Ok(()), Ok(())])
        .with_renders(vec![Ok(render_bytes("one"))]);
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge =
        bridge_with(committed_replica("zero"), factory).expect("valid bridge identity constructs");

    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::Loaded { .. }
    ));
    assert!(matches!(
        bridge.render(&render_env()).expect("valid render env"),
        RenderOutcome::Accepted { .. }
    ));
    assert!(bridge.baseline().is_some());
    drain_events(&events);

    bridge.replace_replica(committed_replica("two"));
    assert!(bridge.baseline().is_some(), "case=baseline-preserved");
    assert!(bridge.render_pending(), "case=replacement-requires-render");
    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::Loaded { .. }
    ));
    assert_eq!(
        drain_events(&events),
        vec![Observed::Load(encode_node(&state("two")))],
        "case=new-replica-state-loads-into-live-viewer"
    );
}

#[test]
fn viewer_traps_stop_re_creation_at_the_trap_budget() {
    // WR-56 through WR-58: one spare trapping viewer proves the stop comes
    // from the budget, not from an exhausted factory.
    let (events_tx, events) = sync_channel(64);
    let budget = usize::try_from(MAX_VIEWER_TRAPS).expect("small budget");
    let viewers = (0..=budget)
        .map(|_| {
            ScriptedViewer::new(events_tx.clone()).with_renders(vec![Err(WasmEngineError::Trap)])
        })
        .collect();
    let factory = scripted_factory(events_tx, viewers);
    let mut bridge =
        bridge_with(committed_replica("zero"), factory).expect("valid bridge identity constructs");

    let mut instantiations = 0;
    for round in 1..=MAX_VIEWER_TRAPS {
        let outcome = bridge.render(&render_env()).expect("render outcome");
        assert!(
            matches!(outcome, RenderOutcome::RenderFailed { .. }),
            "case=trap-{round} outcome={outcome:?}"
        );
        assert_eq!(bridge.viewer_trap_count(), round, "case=trap-{round}");
        instantiations += drain_events(&events)
            .iter()
            .filter(|event| **event == Observed::Instantiated)
            .count();
        feed_snapshot(&mut bridge, u64::from(round), 1, &format!("s{round}"));
    }
    assert_eq!(instantiations, budget, "case=one-instance-per-trap");

    assert!(
        matches!(
            bridge.refresh_state(),
            StateRefresh::TrapBudgetExhausted { .. }
        ),
        "case=budget-exhausted"
    );
    let outcome = bridge.render(&render_env()).expect("render outcome");
    // The same position is not retried (WR-50), so render reports that.
    assert_eq!(
        outcome,
        RenderOutcome::Unavailable {
            reason: ViewerUnavailable::LoadRetrySuppressed
        },
        "case=unavailable-after-budget"
    );
    feed_snapshot(&mut bridge, u64::from(MAX_VIEWER_TRAPS) + 1, 1, "later");
    assert!(
        matches!(
            bridge.refresh_state(),
            StateRefresh::TrapBudgetExhausted { .. }
        ),
        "case=later-position-exhausted"
    );
    assert!(
        drain_events(&events).is_empty(),
        "case=no-instantiation-after-budget"
    );
}

const ADDITIVE_VIEWER: &[u8] =
    include_bytes!("../../wasm-engine/fixtures/bin/additive-viewer.component.wasm");

#[test]
fn v1_1_settings_changed_runs_once_after_load_before_first_render() {
    let (events_tx, events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone()).v1_1();
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");
    let state_bytes = encode_node(&state("initial"));

    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::Loaded { .. }
    ));
    assert_eq!(
        drain_events(&events),
        vec![
            Observed::Instantiated,
            Observed::Load(state_bytes),
            Observed::SettingsChanged,
        ],
        "case=settings-changed-after-load-before-render"
    );
    assert!(bridge.render_pending(), "case=render-pending");
    assert!(bridge.render(&render_env()).is_ok(), "case=render");
    assert_eq!(
        drain_events(&events),
        vec![Observed::Render],
        "case=no-second-settings-changed-before-render"
    );
}

#[test]
fn v1_1_settings_changed_failure_follows_load_failure_policy() {
    let (events_tx, events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone()).with_settings(vec![Err(
        WasmEngineError::AppError("settings failed".to_owned()),
    )]);
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");

    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::LoadFailed {
            error: WasmEngineError::AppError(_),
            ..
        }
    ));
    assert!(!bridge.viewer_ready(), "case=not-ready");
    assert_eq!(
        drain_events(&events).len(),
        3,
        "case=instantiate-load-settings"
    );
    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::LoadRetrySuppressed { .. }
    ));
    assert!(drain_events(&events).is_empty(), "case=no-retry-loop");

    feed_snapshot(&mut bridge, 1, 1, "one");
    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::Loaded { .. }
    ));
    assert!(bridge.viewer_ready(), "case=recovered-on-later-state");
}

#[test]
fn v1_1_settings_changed_trap_counts_and_retires_like_other_traps() {
    let (events_tx, _events) = sync_channel(16);
    let viewer =
        ScriptedViewer::new(events_tx.clone()).with_settings(vec![Err(WasmEngineError::Trap)]);
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");
    assert!(matches!(
        bridge.refresh_state(),
        StateRefresh::LoadFailed {
            error: WasmEngineError::Trap,
            ..
        }
    ));
    assert!(!bridge.viewer_ready(), "case=trap-not-ready");
    assert_eq!(bridge.viewer_trap_count(), 1, "case=trap-counted-once");
    assert!(matches!(
        bridge.render(&render_env()),
        Ok(RenderOutcome::Unavailable { .. })
    ));
}

#[test]
fn pending_query_surfaces_once_and_query_result_delivers_then_renders() {
    let (events_tx, events) = sync_channel(32);
    let viewer = ScriptedViewer::new(events_tx.clone())
        .with_pending_query("scrollback_before", b"request-bytes");
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");
    bridge.render(&render_env()).expect("first render");
    let _ = drain_events(&events);

    let query = bridge.take_pending_query().expect("pending query surfaces");
    assert_eq!(query.method(), "scrollback_before", "case=method");
    assert_eq!(query.payload(), b"request-bytes", "case=payload");
    assert!(
        bridge.take_pending_query().is_none(),
        "case=surfaced-once-wh-67"
    );

    bridge
        .deliver_query_result("scrollback_before", Some(b"response-bytes"))
        .expect("query result delivers");
    assert!(
        bridge.render_pending(),
        "case=render-after-query-result-wh-68"
    );
    assert!(
        bridge.take_pending_query().is_none(),
        "case=no-pending-after-delivery"
    );
    assert_eq!(
        drain_events(&events),
        vec![Observed::QueryResult {
            method: "scrollback_before".to_owned(),
            response: Some(b"response-bytes".to_vec()),
        }],
        "case=query-result-delivered"
    );
    bridge
        .render(&render_env())
        .expect("render after query result");
    assert_eq!(
        drain_events(&events),
        vec![Observed::Render],
        "case=render-run"
    );
}

#[test]
fn query_result_failure_marks_viewer_unavailable_and_trap_counts() {
    let (events_tx, _events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone())
        .with_pending_query("q", b"")
        .with_query_results(vec![Err(WasmEngineError::AppError(
            "bad result".to_owned(),
        ))]);
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");
    bridge.render(&render_env()).expect("first render");
    let _ = bridge.take_pending_query().expect("pending query");

    let error = bridge
        .deliver_query_result("q", Some(b"ok"))
        .expect_err("guest rejection follows viewer failure policy");
    assert!(
        matches!(error, QueryResultError::Viewer(_)),
        "case=viewer-error"
    );
    assert!(!bridge.viewer_ready(), "case=marked-unavailable");
    assert!(matches!(
        bridge.render(&render_env()),
        Ok(RenderOutcome::Unavailable {
            reason: ViewerUnavailable::ViewerNotReady
        })
    ));

    let (events_tx, _events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone())
        .with_pending_query("q", b"")
        .with_query_results(vec![Err(WasmEngineError::Trap)]);
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");
    bridge.render(&render_env()).expect("first render");
    let _ = bridge.take_pending_query().expect("pending query");
    assert!(matches!(
        bridge.deliver_query_result("q", None),
        Err(QueryResultError::Viewer(WasmEngineError::Trap))
    ));
    assert_eq!(
        bridge.viewer_trap_count(),
        1,
        "case=query-result-trap-counted"
    );
}

#[test]
fn settings_snapshot_change_notifies_only_when_bytes_change() {
    let (events_tx, events) = sync_channel(32);
    let viewer = ScriptedViewer::new(events_tx.clone()).with_snapshot(SNAPSHOT_OLD);
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");
    bridge.render(&render_env()).expect("first render");
    let _ = drain_events(&events);

    assert_eq!(
        bridge.replace_settings_snapshot(SNAPSHOT_OLD.to_vec()),
        Ok(false),
        "case=equal-snapshot-no-notification"
    );
    assert!(drain_events(&events).is_empty(), "case=no-events");
    assert_eq!(
        bridge.replace_settings_snapshot(SNAPSHOT_NEW.to_vec()),
        Ok(true),
        "case=changed-snapshot-notifies"
    );
    assert!(bridge.render_pending(), "case=render-scheduled");
    assert_eq!(
        drain_events(&events),
        vec![
            Observed::SnapshotReplaced(SNAPSHOT_NEW.to_vec()),
            Observed::SettingsChanged,
        ],
        "case=settings-changed-on-change"
    );
    let oversized = vec![0; MAX_SETTINGS_SNAPSHOT_BYTES + 1];
    assert_eq!(
        bridge.replace_settings_snapshot(oversized),
        Ok(false),
        "case=over-bound-rejected"
    );
    assert_eq!(
        bridge.replace_settings_snapshot(b"not-a-snapshot".to_vec()),
        Ok(false),
        "case=malformed-rejected"
    );
}

#[test]
fn invalid_snapshot_replacement_leaves_pending_snapshot_unchanged() {
    let (events_tx, events) = sync_channel(32);
    let viewer = ScriptedViewer::new(events_tx.clone()).with_snapshot(SNAPSHOT_OLD);
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");
    assert_eq!(
        bridge.replace_settings_snapshot(SNAPSHOT_NEW.to_vec()),
        Ok(false),
        "case=pending-before-viewer"
    );
    assert_eq!(
        bridge.replace_settings_snapshot(b"malformed".to_vec()),
        Ok(false),
        "case=invalid-ignored"
    );
    bridge.render(&render_env()).expect("render");
    let observed = drain_events(&events);
    assert!(
        observed.contains(&Observed::SnapshotReplaced(SNAPSHOT_NEW.to_vec())),
        "case=valid-pending-applied observed={observed:?}"
    );
    assert!(
        !observed.iter().any(
            |event| matches!(event, Observed::SnapshotReplaced(bytes) if bytes != SNAPSHOT_NEW)
        ),
        "case=invalid-not-applied"
    );
}

#[test]
fn deck_viewer_host_validates_snapshot_bytes() {
    use lattice_wasm_engine::ViewerHost;

    let (effects, _calls) = recording_effects();
    assert!(
        DeckViewerHost::try_new(b"snapshot".to_vec(), effects.clone()).is_err(),
        "case=invalid-snapshot-rejected"
    );
    let mut host =
        DeckViewerHost::try_new(snapshot_bytes(), effects).expect("canonical snapshot accepted");
    assert_eq!(
        host.settings_snapshot_bytes(),
        snapshot_bytes(),
        "case=cached"
    );
    assert_eq!(host.settings_snapshot(), snapshot_bytes(), "case=served");
    assert_eq!(host.query("search", b"q"), Ok(()), "case=query-ok");
    assert!(
        !host.replace_settings_snapshot(b"bad".to_vec()),
        "case=invalid-replace-rejected"
    );
    assert_eq!(
        host.settings_snapshot(),
        snapshot_bytes(),
        "case=invalid-replace-unchanged"
    );
    assert!(
        !host.replace_settings_snapshot(SNAPSHOT_OLD.to_vec()),
        "case=same-snapshot"
    );
    assert!(
        host.replace_settings_snapshot(SNAPSHOT_NEW.to_vec()),
        "case=new-snapshot"
    );
    assert_eq!(
        host.settings_snapshot(),
        SNAPSHOT_NEW.to_vec(),
        "case=cache-updated"
    );
    assert!(
        !host.replace_settings_snapshot(vec![0; MAX_SETTINGS_SNAPSHOT_BYTES + 1]),
        "case=over-bound"
    );
    assert_eq!(
        UnavailableEffects.dispatch(None, EffectCall::Open("x".to_owned())),
        Err("effects unavailable".to_owned()),
        "case=unavailable-errors"
    );
}

#[test]
fn deck_viewer_host_dispatches_validated_effects_in_order() {
    use lattice_wasm_engine::ViewerHost;

    let (effects, calls) = recording_effects();
    let mut host =
        DeckViewerHost::try_new(snapshot_bytes(), effects).expect("canonical snapshot accepted");
    assert_eq!(
        host.effect("write_clipboard", &encode_string("copied")),
        Ok(()),
        "case=clipboard-accepted"
    );
    assert_eq!(
        host.effect("open", &encode_string("https://example.com")),
        Ok(()),
        "case=open-accepted"
    );
    let notify =
        NotifyEffect::try_new("title".to_owned(), "body".to_owned()).expect("valid notify payload");
    assert_eq!(
        host.effect("notify", &encode_notify(&notify)),
        Ok(()),
        "case=notify-accepted"
    );
    assert_eq!(
        calls.recv().expect("clipboard dispatched"),
        EffectCall::WriteClipboard("copied".to_owned()),
        "case=clipboard-call"
    );
    assert_eq!(
        calls.recv().expect("open dispatched"),
        EffectCall::Open("https://example.com".to_owned()),
        "case=open-call"
    );
    assert_eq!(
        calls.recv().expect("notify dispatched"),
        EffectCall::Notify(notify),
        "case=notify-call"
    );
    assert_eq!(
        host.effect("bogus", &[]),
        Err("unknown-effect".to_owned()),
        "case=unknown-method"
    );
    assert_eq!(
        host.effect("write_clipboard", &[1]),
        Err("invalid-effect-payload".to_owned()),
        "case=malformed-payload"
    );
    assert_eq!(
        host.effect("open", &vec![0; MAX_EFFECT_PAYLOAD_BYTES + 1]),
        Err("effect-payload-too-large".to_owned()),
        "case=over-bound"
    );
    assert!(calls.try_recv().is_err(), "case=rejected-not-dispatched");
}

#[test]
fn deck_viewer_host_propagates_dispatcher_refusal() {
    use lattice_wasm_engine::ViewerHost;

    let (tx, _rx) = sync_channel(4);
    let effects = Arc::new(RecordingEffects {
        calls: tx,
        error: Some("denied".to_owned()),
    });
    let mut host = DeckViewerHost::try_new(snapshot_bytes(), effects).expect("valid host");
    assert_eq!(
        host.effect("open", &encode_string("https://example.com")),
        Err("denied".to_owned()),
        "case=dispatcher-error-returned"
    );
}

fn compile_additive_viewer() -> lattice_wasm_engine::CompiledViewerV1_1 {
    use lattice_wasm_engine::{EngineLimits, ViewerGrants, WasmEngine};

    WasmEngine::new(EngineLimits::default())
        .expect("engine")
        .compile_viewer_v1_1(
            ADDITIVE_VIEWER,
            ViewerGrants::from_manifest(1, 1, 1, 1, true),
        )
        .expect("1.1 viewer compiles with manifest-derived grants")
}

#[test]
fn hosted_factory_runs_real_1_1_viewer_host_calls() {
    let (effects, calls) = recording_effects();
    assert!(
        HostedViewerFactory::new(
            compile_additive_viewer(),
            b"not-a-snapshot".to_vec(),
            effects.clone(),
        )
        .is_err(),
        "case=invalid-factory-snapshot"
    );
    let factory = HostedViewerFactory::new(compile_additive_viewer(), snapshot_bytes(), effects)
        .expect("canonical snapshot accepted");
    assert_eq!(
        factory.settings_snapshot_bytes(),
        snapshot_bytes(),
        "case=factory-snapshot"
    );
    let mut driver = factory
        .instantiate_viewer()
        .expect("instantiates with per-instance host");
    driver.load(b"state").expect("load");
    driver
        .settings_changed()
        .expect("settings-changed reads host snapshot");
    assert_eq!(
        driver.render(&render_env()).expect("render"),
        format!("tree:{IID_TEXT}").into_bytes(),
        "case=render-tree"
    );
    let actions = driver.handle(b"effect").expect("accepted effect");
    assert_eq!(actions.len(), 1, "case=effect-action");
    let expected_notify =
        NotifyEffect::try_new("title".to_owned(), "body".to_owned()).expect("valid notify");
    assert_eq!(
        calls.recv().expect("effect dispatched"),
        EffectCall::Notify(expected_notify),
        "case=effect-dispatched"
    );
    assert_eq!(
        driver.handle(b"bad-effect"),
        Err(WasmEngineError::AppError("unknown-effect".to_owned())),
        "case=unknown-effect-rejected"
    );
}

#[test]
fn hosted_factory_driver_routes_query_and_snapshot_replacement() {
    let (effects, _calls) = recording_effects();
    let factory = HostedViewerFactory::new(compile_additive_viewer(), snapshot_bytes(), effects)
        .expect("canonical snapshot accepted");
    let mut driver = factory
        .instantiate_viewer()
        .expect("instantiates with per-instance host");
    driver.load(b"state").expect("load");
    driver
        .settings_changed()
        .expect("settings-changed reads host snapshot");
    driver.handle(b"query").expect("query queues");
    assert_eq!(
        driver.pending_query(),
        Some(("search".to_owned(), b"payload".to_vec())),
        "case=pending-query-payload"
    );
    driver
        .query_result("search", Some(b"response"))
        .expect("query-result delivers");
    assert_eq!(driver.pending_query(), None, "case=pending-cleared");
    assert!(
        driver.replace_settings_snapshot(SNAPSHOT_NEW.to_vec()),
        "case=driver-snapshot-changed"
    );
    assert!(
        !driver.replace_settings_snapshot(SNAPSHOT_NEW.to_vec()),
        "case=driver-snapshot-same"
    );
    driver
        .settings_changed()
        .expect("settings-changed after snapshot change");
}

#[test]
fn stale_query_reply_for_old_generation_does_not_touch_new_viewer() {
    let (events_tx, events) = sync_channel(32);
    let first = ScriptedViewer::new(events_tx.clone()).with_pending_query("q", b"old");
    let second = ScriptedViewer::new(events_tx.clone()).with_pending_query("q", b"new");
    let factory = scripted_factory(events_tx, vec![first, second]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");
    bridge.render(&render_env()).expect("first render");
    let old_generation = bridge.viewer_generation();
    assert_eq!(
        bridge.take_pending_query().expect("old query").payload(),
        b"old",
        "case=old-query"
    );
    let _ = drain_events(&events);

    assert!(matches!(
        bridge.recover_viewer(),
        StateRefresh::Loaded { .. }
    ));
    let new_generation = bridge.viewer_generation();
    assert_ne!(new_generation, old_generation, "case=generation-advanced");
    let _ = drain_events(&events);
    assert_eq!(
        bridge.take_pending_query().expect("new query").payload(),
        b"new",
        "case=new-query"
    );

    bridge
        .deliver_query_result_for(old_generation, "q", Some(b"stale"))
        .expect("stale reply dropped");
    assert!(bridge.viewer_ready(), "case=new-viewer-untouched");
    assert!(drain_events(&events).is_empty(), "case=stale-not-delivered");
    assert!(
        bridge.take_pending_query().is_none(),
        "case=new-query-still-surfaced"
    );

    bridge
        .deliver_query_result_for(new_generation, "q", Some(b"fresh"))
        .expect("fresh reply delivered");
    assert_eq!(
        drain_events(&events),
        vec![Observed::QueryResult {
            method: "q".to_owned(),
            response: Some(b"fresh".to_vec()),
        }],
        "case=fresh-delivered"
    );
}

#[test]
fn over_bound_query_response_delivers_none_and_clears_surfaced_query() {
    let (events_tx, events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone()).with_pending_query("q", b"");
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");
    bridge.render(&render_env()).expect("first render");
    let _ = drain_events(&events);
    let _ = bridge.take_pending_query().expect("pending query");

    let oversized = vec![0u8; MAX_QUERY_RESPONSE_BYTES + 1];
    bridge
        .deliver_query_result("q", Some(&oversized))
        .expect("over-bound response delivers none");
    assert_eq!(
        drain_events(&events),
        vec![Observed::QueryResult {
            method: "q".to_owned(),
            response: None,
        }],
        "case=over-bound-delivered-as-none"
    );
    assert!(bridge.render_pending(), "case=render-scheduled");
    assert!(
        bridge.take_pending_query().is_none(),
        "case=surfaced-cleared"
    );
    assert!(bridge.viewer_ready(), "case=viewer-stays-ready");
}

#[test]
fn query_result_contract_mismatch_retires_viewer_and_clears_query_state() {
    let (events_tx, events) = sync_channel(16);
    let viewer = ScriptedViewer::new(events_tx.clone())
        .with_pending_query("q", b"")
        .with_query_results(vec![Err(WasmEngineError::Contract(
            WasmRuntimeError::QueryResultMismatch,
        ))]);
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");
    bridge.render(&render_env()).expect("first render");
    let generation = bridge.viewer_generation();
    let _ = bridge.take_pending_query().expect("pending query");
    let _ = drain_events(&events);

    assert!(matches!(
        bridge.deliver_query_result("q", None),
        Err(QueryResultError::Viewer(WasmEngineError::Contract(
            WasmRuntimeError::QueryResultMismatch
        )))
    ));
    assert!(!bridge.viewer_ready(), "case=viewer-unavailable");
    assert_ne!(
        bridge.viewer_generation(),
        generation,
        "case=viewer-retired"
    );
    assert!(
        bridge.take_pending_query().is_none(),
        "case=surfaced-cleared"
    );
    assert!(
        matches!(
            bridge.render(&render_env()),
            Ok(RenderOutcome::Unavailable {
                reason: ViewerUnavailable::ViewerNotReady
            })
        ),
        "case=placeholder"
    );
}

/// A viewer may change what it shows in `handle` with no state change, such as
/// scrolling, so the next pump must render again.
#[test]
fn a_handled_event_schedules_a_render_without_a_state_change() {
    let (events_tx, events) = sync_channel(32);
    let viewer = ScriptedViewer::new(events_tx.clone());
    let factory = scripted_factory(events_tx, vec![viewer]);
    let mut bridge = bridge_with(committed_replica("initial"), factory)
        .expect("valid bridge identity constructs");
    bridge.render(&render_env()).expect("first render");
    assert!(!bridge.render_pending(), "case=clean-after-render");
    bridge
        .handle_input(&InputEventRecord {
            key: "terminal".to_owned(),
            event: InputEvent::Press,
        })
        .expect("handle");
    assert!(bridge.render_pending(), "case=render-after-handle");
    let _ = drain_events(&events);
}
