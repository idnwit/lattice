use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, mpsc::TryRecvError};

use lattice_input_events::{InputEvent, InputEventRecord, encode_event};
use lattice_sync_replica::{Replica, ReplicaConfig, ReplicaInput, ReplicaOutput};
use lattice_sync_state::{Node, Registry, encode_node};
use lattice_sync_wire::{SyncMessage, encode_message};
use lattice_view_tree::{DiffOp, Tone, ViewNode, ViewTree, Widget, encode_tree};
use lattice_wasm_engine::WasmEngineError;
use lattice_wasm_runtime::{Action, MAX_VIEWER_TRAPS, RenderEnv};
use lattice_workspace::InstanceId;

use crate::{
    DeckBridge, DeckBridgeError, InputError, RenderOutcome, StateRefresh, ViewerDriver,
    ViewerFactory, ViewerUnavailable,
};

const IID_TEXT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const APP_ID: &str = "test.app";

#[derive(Clone, Debug, PartialEq, Eq)]
enum Observed {
    Instantiated,
    Load(Vec<u8>),
    Render,
    Handle(Vec<u8>),
}

#[derive(Clone)]
struct ScriptedViewer {
    events: SyncSender<Observed>,
    loads: VecDeque<Result<(), WasmEngineError>>,
    renders: VecDeque<Result<Vec<u8>, WasmEngineError>>,
    handles: VecDeque<Result<Vec<Action>, WasmEngineError>>,
    dead: bool,
}

impl ScriptedViewer {
    fn new(events: SyncSender<Observed>) -> Self {
        Self {
            events,
            loads: VecDeque::new(),
            renders: VecDeque::new(),
            handles: VecDeque::new(),
            dead: false,
        }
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
        Ok(vec![1]),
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
            vocabulary_version: 1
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
