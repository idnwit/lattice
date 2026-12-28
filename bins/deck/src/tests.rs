//! Binary-level tests: the GPUI deck over the real demo worker, with the real
//! WASM viewer and runner. Every wait is bounded.

pub(super) mod app_picker;
mod context_actions;
mod logging_tests;
mod node;
mod pairing;
mod projects;
mod sessions;
mod settings;
mod terminal;

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::Duration;

use gpui::{
    AppContext as _, Empty, Entity, HeadlessAppContext, Modifiers, TestAppContext,
    VisualTestContext, px, size,
};
use lattice_app_package::{
    GetRequest, GetResponse, METHOD_GET, decode_canonical, encode_canonical,
};
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{
    AddWorkerFrame, AddWorkerPhase, ChromeInput, LinkState, PlacementContent, PlacementFrame,
    ShellFrame, ShellInput, ShellSurface, ViewerInput, WorkerId,
};
use lattice_demo_common::{KEY_COUNT, KEY_INCREMENT};
use lattice_demo_package::{CANONICAL_PACKAGE_ID, PACKAGE_BYTES};
use lattice_identity::NodeKey;
use lattice_input_events::InputEvent;
use lattice_link_contract::{Chain, NodeId, PathKind, PeerState};
use lattice_node::{LivePinError, PeerStatus, PinStates, StatusMap};
use lattice_pairing::{
    Config, PeerPin, Role, load_config, load_or_create_identity, render_config_payload, save_config,
};
use lattice_reliable_contract::{CloseReason, ReliableConn};
use lattice_reliable_memory::{MemoryConn, conn_pair};
use lattice_rpc::RpcConn;
use lattice_view_tree::Widget;
use tokio::sync::{oneshot, watch};

use crate::demo_worker::{self, WORKER_NODE};
use crate::fixtures::demo_iid;
use crate::host::{self, DeckHost};
use crate::io::DeckIo;
use crate::startup::{PinnedWorker, worker_id};
use crate::uplink::{self, DialFuture, Uplink};

/// Wall-clock deadline and polling sleep for `wait`; avoids spurious
/// spin-count timeouts under parallel CI load.
const WAIT_TIMEOUT: Duration = Duration::from_secs(90);
const MAX_ROUNDS: usize = 100_000;
const ROUND_SLEEP: Duration = Duration::from_millis(1);

/// Selector of the demo increment button on the main surface.
const INCREMENT: &str = "main:demo.increment";

/// Title of the in-process demo worker in the deck chrome.
const DEMO_WORKER: &str = "demo-worker";

/// Bounded test logs for live-pin calls and dials.
const LIVE_PIN_LOG_LEN: usize = 8;
const DIAL_LOG_LEN: usize = 4;

/// One live-pin installation call recorded by `TestIo`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct LivePinCall {
    peer: NodeId,
    chains: Vec<Chain>,
}

/// Deterministic in-memory implementation of the real-node boundary.
struct TestIo {
    data_dir: Option<PathBuf>,
    config: Config,
    local_peer_id: NodeId,
    /// The uplinks of each peer, one per attempt that dials it.
    uplinks: BTreeMap<NodeId, Vec<Uplink<MemoryConn>>>,
    cancelled: Option<SyncSender<NodeId>>,
    pin_states: Option<watch::Receiver<PinStates>>,
    live_pins: SyncSender<LivePinCall>,
    live_pin_failure: Option<LivePinError>,
    _shutdown_log: SyncSender<()>,
}

impl TestIo {
    fn plain(
        local_peer_id: NodeId,
        uplinks: Vec<Uplink<MemoryConn>>,
    ) -> (Self, Receiver<LivePinCall>, Receiver<()>) {
        let (live_tx, live_rx) = sync_channel(LIVE_PIN_LOG_LEN);
        let (shutdown_tx, shutdown_rx) = sync_channel(1);
        let config = Config::new(Role::Deck, Vec::new(), None).expect("deck config");
        let mut by_peer: BTreeMap<NodeId, Vec<_>> = BTreeMap::new();
        for uplink in uplinks {
            by_peer.entry(uplink.peer).or_default().push(uplink);
        }
        (
            Self {
                data_dir: None,
                config,
                local_peer_id,
                uplinks: by_peer,
                cancelled: None,
                pin_states: None,
                live_pins: live_tx,
                live_pin_failure: None,
                _shutdown_log: shutdown_tx,
            },
            live_rx,
            shutdown_rx,
        )
    }

    fn persistent(
        local_peer_id: NodeId,
        dir: &Path,
        config: Config,
        uplinks: Vec<Uplink<MemoryConn>>,
    ) -> (Self, Receiver<LivePinCall>, Receiver<()>) {
        let (mut io, live_rx, shutdown_rx) = Self::plain(local_peer_id, uplinks);
        io.data_dir = Some(dir.to_path_buf());
        io.config = config;
        (io, live_rx, shutdown_rx)
    }

    fn failing_live_pin(mut self, error: LivePinError) -> Self {
        self.live_pin_failure = Some(error);
        self
    }
}

impl DeckIo<MemoryConn> for TestIo {
    fn local_peer_id(&self) -> NodeId {
        self.local_peer_id
    }

    fn add_pin(&mut self, pin: PeerPin) -> Result<(), &'static str> {
        if self.data_dir.is_none() {
            return Err("config.parse");
        }
        self.live_pins
            .try_send(LivePinCall {
                peer: pin.peer_id(),
                chains: pin.chains(),
            })
            .expect("live-pin log has room");
        if let Some(error) = self.live_pin_failure {
            return Err(error.code());
        }
        Ok(())
    }

    fn cancel_pin(&mut self, peer: NodeId) {
        if let Some(log) = &self.cancelled {
            log.try_send(peer).expect("cancel log has room");
        }
    }

    fn pin_states(&mut self) -> Option<watch::Receiver<PinStates>> {
        self.pin_states.clone()
    }

    fn uplink(&mut self, peer: NodeId) -> Uplink<MemoryConn> {
        let uplinks = self.uplinks.get_mut(&peer).filter(|all| !all.is_empty());
        uplinks
            .expect("test uplink configured for worker")
            .remove(0)
    }

    fn shut_down(&mut self) {
        let _logged = self._shutdown_log.try_send(());
    }
}

fn peer(seed: u8) -> NodeId {
    NodeKey::from_seed([seed; 32]).node_id()
}

fn worker_of(peer: NodeId) -> WorkerId {
    worker_id(peer).expect("64-character peer hex fits a worker id")
}

fn pinned(peer: NodeId, title: &str) -> PinnedWorker {
    PinnedWorker {
        peer,
        title: title.to_owned(),
        relay_host: String::new(),
    }
}

/// The status watch of the in-process pair: one direct path, rtt 0.
fn direct_status(peer: NodeId) -> watch::Receiver<StatusMap> {
    let status = PeerStatus {
        state: Some(PeerState::Up),
        path: Some(PathKind::Direct),
        rtt: Some(Duration::ZERO),
    };
    let (_tx, rx) = watch::channel(StatusMap::from([(peer, status)]));
    rx
}

/// The in-process pair's status watch: one direct path with rtt 0.
fn memory_uplink_for(peer: NodeId, rpc: RpcConn<MemoryConn>) -> Uplink<MemoryConn> {
    let status = direct_status(peer);
    let mut once = Some(rpc);
    Uplink {
        peer,
        dial: Box::new(move || -> DialFuture<MemoryConn> {
            match once.take() {
                Some(rpc) => Box::pin(async move { Ok(rpc) }),
                None => Box::pin(std::future::pending()),
            }
        }),
        status,
    }
}

/// A live memory worker of `peer`, plus a probe that can close its connection.
fn demo_uplink(peer: NodeId) -> (RpcConn<MemoryConn>, Uplink<MemoryConn>) {
    let rpc = demo_worker::connect().expect("demo worker starts");
    let probe = RpcConn::new(rpc.conn().clone());
    (probe, memory_uplink_for(peer, rpc))
}

/// An uplink that dials `first`, then waits for `gate` before dialing
/// `second` (from a fresh demo worker), then waits forever.
fn redial_uplink(
    peer: NodeId,
    first: RpcConn<MemoryConn>,
    second: RpcConn<MemoryConn>,
    gate: oneshot::Receiver<()>,
) -> Uplink<MemoryConn> {
    let status = direct_status(peer);
    let mut first = Some(first);
    let mut second = Some(second);
    let mut gate = Some(gate);
    let mut calls = 0_u8;
    Uplink {
        peer,
        dial: Box::new(move || -> DialFuture<MemoryConn> {
            calls = calls.saturating_add(1);
            match calls {
                1 => {
                    let rpc = first.take().expect("first rpc");
                    Box::pin(async move { Ok(rpc) })
                }
                2 => {
                    let rpc = second.take().expect("second rpc");
                    let gate = gate.take().expect("redial gate");
                    Box::pin(async move {
                        // Wait for the test to observe the offline window.
                        drop(gate.await);
                        Ok(rpc)
                    })
                }
                _ => Box::pin(std::future::pending()),
            }
        }),
        status,
    }
}

/// An uplink that records its first dial and neither drops nor serves the
/// connection: enough for a connecting rail entry and a bound session.
fn signaled_uplink(
    peer: NodeId,
    rpc: RpcConn<MemoryConn>,
    dialed: SyncSender<()>,
) -> Uplink<MemoryConn> {
    let (_status_tx, status) = watch::channel(StatusMap::new());
    let mut once = Some(rpc);
    let mut dialed = Some(dialed);
    Uplink {
        peer,
        dial: Box::new(move || -> DialFuture<MemoryConn> {
            if let Some(sender) = dialed.take() {
                sender.try_send(()).expect("dial log has room");
            }
            match once.take() {
                Some(rpc) => Box::pin(async move { Ok(rpc) }),
                None => Box::pin(std::future::pending()),
            }
        }),
        status,
    }
}

fn pending_uplink(peer: NodeId) -> Uplink<MemoryConn> {
    let (_status_tx, status) = watch::channel(StatusMap::new());
    Uplink {
        peer,
        dial: Box::new(move || -> DialFuture<MemoryConn> { Box::pin(std::future::pending()) }),
        status,
    }
}

fn test_host(
    io: TestIo,
    workers: Vec<PinnedWorker>,
    selected: Option<NodeId>,
) -> DeckHost<MemoryConn> {
    DeckHost::new(Box::new(io), workers, selected).expect("deck host builds")
}

/// An unbound deck host and a connection probe.
fn connect() -> (DeckHost<MemoryConn>, RpcConn<MemoryConn>) {
    deck_over(demo_worker::connect().expect("demo worker starts"))
}

fn deck_over(rpc: RpcConn<MemoryConn>) -> (DeckHost<MemoryConn>, RpcConn<MemoryConn>) {
    let probe = RpcConn::new(rpc.conn().clone());
    let worker = NodeId::from_bytes(WORKER_NODE);
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), vec![memory_uplink_for(worker, rpc)]);
    let workers = vec![PinnedWorker {
        peer: worker,
        title: DEMO_WORKER.to_owned(),
        relay_host: String::new(),
    }];
    let deck = test_host(io, workers, None);
    (deck, probe)
}

/// A test window over a started host.
fn open<C>(deck: DeckHost<C>) -> (Entity<DeckHost<C>>, VisualTestContext)
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let mut app = TestAppContext::single();
    let host: Entity<DeckHost<C>> = app.update(|cx| host::start(deck, cx));
    let window = app.add_window(|_, cx| host::deck_view(&host, cx));
    let cx = VisualTestContext::from_window(window.into(), &app);
    (host, cx)
}

/// The frame the view shows, after the scheduler parks.
fn shown<C>(host: &Entity<DeckHost<C>>, cx: &mut VisualTestContext) -> ShellFrame
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    cx.run_until_parked();
    host.read_with(cx, |host, _| host.shown().clone())
}

fn send<C>(
    host: &Entity<DeckHost<C>>,
    cx: &mut VisualTestContext,
    input: ShellInput,
) -> (Delivery, ShellFrame)
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    host.update(cx, |host, cx| host.input(input, cx))
}

fn chrome(input: ChromeInput) -> ShellInput {
    ShellInput::Chrome(input)
}

fn select_worker<C>(
    host: &Entity<DeckHost<C>>,
    cx: &mut VisualTestContext,
    id: &WorkerId,
) -> ShellFrame
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let (delivery, frame) = send(host, cx, chrome(ChromeInput::SelectWorker(id.clone())));
    assert_eq!(delivery, Delivery::Accepted, "case=select-worker");
    frame
}

fn placement(frame: &ShellFrame) -> &PlacementFrame {
    &frame.workspace().sessions()[0].tabs()[0].placements()[0]
}

fn first_placement(frame: &ShellFrame) -> Option<&PlacementFrame> {
    frame
        .workspace()
        .sessions()
        .first()?
        .tabs()
        .first()?
        .placements()
        .first()
}

/// The demo count text, when the placement is ready.
fn shown_count(frame: &ShellFrame) -> Option<String> {
    let PlacementContent::Ready { nodes, .. } = first_placement(frame)?.content() else {
        return None;
    };
    nodes
        .iter()
        .find(|node| node.key == KEY_COUNT)
        .and_then(|node| match &node.widget {
            Widget::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
}

fn counts(value: &'static str) -> impl Fn(&ShellFrame) -> bool {
    move |frame| shown_count(frame).as_deref() == Some(value)
}

/// The link a closed in-process connection reports (`ReliableError::code`).
const CLOSED: LinkState = LinkState::Offline {
    code: "reliable.closed",
};

fn offline(frame: &ShellFrame) -> bool {
    first_placement(frame).is_some_and(|placement| placement.link() == &CLOSED)
}

/// Rounds that give the demo worker time to publish one change.
const PUBLISH_ROUNDS: usize = 3_000;

/// Runs `step` and returns the host frame once `done`, before `WAIT_TIMEOUT`.
fn wait(
    case: &str,
    mut step: impl FnMut() -> ShellFrame,
    done: impl Fn(&ShellFrame) -> bool,
) -> ShellFrame {
    let deadline = std::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        let frame = step();
        if done(&frame) {
            return frame;
        }
        if std::time::Instant::now() >= deadline {
            panic!(
                "case={case} timed out: count={:?} notice={:?} workers={:?}",
                shown_count(&frame),
                first_placement(&frame).and_then(|placement| placement.notice()),
                frame.workers().len()
            );
        }
        thread::sleep(ROUND_SLEEP);
    }
}

fn click_increment<C>(host: &Entity<DeckHost<C>>, cx: &mut VisualTestContext)
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let bounds = cx.debug_bounds(INCREMENT).expect("increment is rendered");
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
    let _ = shown(host, cx);
}

#[test]
fn a_click_on_increment_reaches_the_worker_and_shows_count_1() {
    let (deck, _probe) = connect();
    let (host, mut cx) = open(deck);
    wait("count-0", || shown(&host, &mut cx), counts("Count: 0"));

    let bounds = cx.debug_bounds(INCREMENT).expect("increment is rendered");
    cx.simulate_click(bounds.center(), Modifiers::none());
    wait("count-1", || shown(&host, &mut cx), counts("Count: 1"));
    assert!(
        placement(&shown(&host, &mut cx)).notice().is_none(),
        "case=no-refusal"
    );
}

/// A bound host without a pump loop: the test turns the loop by hand.
#[test]
fn a_viewer_input_applies_no_synced_state_in_27() {
    let rpc = demo_worker::connect().expect("demo worker starts");
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), Vec::new());
    let worker = NodeId::from_bytes(WORKER_NODE);
    let workers = vec![PinnedWorker {
        peer: worker,
        title: DEMO_WORKER.to_owned(),
        relay_host: String::new(),
    }];
    let mut app = TestAppContext::single();
    let host = app.new(|_| test_host(io, workers, None));
    let mut cx = VisualTestContext::from_window(app.add_window(|_, _| Empty).into(), &app);
    // The uplink binds the session and serves the worker's calls, as at startup.
    let uplink = memory_uplink_for(worker, rpc);
    cx.update(|_, cx| {
        // Kept running for the whole test, not tied to a binding.
        uplink::follow(&host, uplink, cx).map(gpui::Task::detach)
    });
    let apply = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        host.update(cx, DeckHost::pump_once);
        host.read_with(cx, |host, _| host.shown().clone())
    };
    wait("count-0", || apply(&mut cx), counts("Count: 0"));
    let press = ShellInput::Viewer(ViewerInput::new(
        demo_iid(),
        ShellSurface::Main,
        KEY_INCREMENT,
        InputEvent::Press,
    ));
    // The first intent also warms the worker's runner, which is slow.
    let (delivery, _) = send(&host, &mut cx, press.clone());
    assert_eq!(delivery, Delivery::Accepted, "case=first");
    wait("count-1", || apply(&mut cx), counts("Count: 1"));
    send(&host, &mut cx, press.clone());
    // The worker publishes the count and it reaches the deck's queues.
    for _ in 0..PUBLISH_ROUNDS {
        cx.run_until_parked();
        thread::sleep(ROUND_SLEEP);
    }
    let (_, frame) = send(&host, &mut cx, press);
    assert_eq!(
        shown_count(&frame).as_deref(),
        Some("Count: 1"),
        "case=input"
    );
    wait("count-3", || apply(&mut cx), counts("Count: 3"));
}

#[test]
fn window_open_failure_maps_to_deck_window_and_absence_is_ok() {
    let (detail_tx, detail_rx) = sync_channel(1);
    assert!(crate::window_result(&detail_rx).is_ok(), "case=empty");
    detail_tx
        .try_send("no display".to_owned())
        .expect("send detail");
    let error = crate::window_result(&detail_rx).expect_err("window failure");
    assert_eq!(error.code(), "deck.window", "case=code");
    assert!(error.message().contains("no display"), "case=detail");
    let (detail_tx, detail_rx) = sync_channel::<String>(1);
    drop(detail_tx);
    assert!(
        crate::window_result(&detail_rx).is_ok(),
        "case=disconnected"
    );
}

#[test]
fn a_closed_connection_shows_the_worker_offline_with_its_code() {
    let (deck, probe) = connect();
    let (host, mut cx) = open(deck);
    wait("count-0", || shown(&host, &mut cx), counts("Count: 0"));

    probe.close(CloseReason::Done);
    wait("offline", || shown(&host, &mut cx), offline);
    let frame = shown(&host, &mut cx);
    assert_eq!(frame.title_bar().link(), Some(&CLOSED), "case=title-bar");
    assert_eq!(
        shown_count(&frame).as_deref(),
        Some("Count: 0"),
        "case=kept"
    );
}

#[test]
fn a_panicking_worker_closes_the_connection_and_shows_offline() {
    let rpc = demo_worker::spawn_worker(|_rpc| panic!("injected demo worker failure"))
        .expect("worker thread starts");
    let (deck, _probe) = deck_over(rpc);
    let (host, mut cx) = open(deck);
    wait(
        "offline",
        || shown(&host, &mut cx),
        |frame| frame.title_bar().link() == Some(&CLOSED),
    );
}

#[test]
fn zero_pinned_workers_start_and_open_the_add_worker_dialog() {
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), Vec::new());
    let deck = test_host(io, Vec::new(), None);
    let (host, mut cx) = open(deck);
    let frame = shown(&host, &mut cx);
    assert!(frame.workers().is_empty(), "case=no-workers");
    assert!(
        frame.workspace().sessions().is_empty(),
        "case=empty-workspace"
    );
    assert_eq!(
        frame.add_worker(),
        &AddWorkerFrame::Closed,
        "case=surface-closed"
    );
    assert_eq!(frame.title_bar().link(), None, "case=no-link");
    let (delivery, frame) = send(&host, &mut cx, chrome(ChromeInput::OpenAddWorker));
    assert_eq!(delivery, Delivery::Accepted, "case=open-dialog");
    match frame.add_worker() {
        AddWorkerFrame::Dialog(dialog) => {
            assert_eq!(dialog.phase(), &AddWorkerPhase::Idle, "case=idle");
        }
        other => panic!("expected dialog, got {other:?}"),
    }
}

#[test]
fn multiple_pins_default_to_the_first_pinned_worker_active() {
    let peer_a = peer(13);
    let peer_b = peer(14);
    let (io, _live_pins, _shutdowns) = TestIo::plain(
        peer(1),
        vec![pending_uplink(peer_a), pending_uplink(peer_b)],
    );
    let workers = vec![pinned(peer_a, "alpha"), pinned(peer_b, "beta")];
    let (host, mut cx) = open(test_host(io, workers, None));
    let frame = shown(&host, &mut cx);
    assert_eq!(frame.workers().len(), 2, "case=two-rail-entries");
    assert_eq!(
        frame.title_bar().worker_title(),
        "alpha",
        "case=first-active"
    );
    let active: Vec<WorkerId> = frame
        .workers()
        .iter()
        .filter(|worker| worker.active())
        .map(|worker| worker.id().clone())
        .collect();
    assert_eq!(active, vec![worker_of(peer_a)], "case=one-active");
}

#[test]
fn two_workers_bind_select_and_render_per_worker_frames() {
    let peer_a = peer(11);
    let peer_b = peer(12);
    let (_probe_a, uplink_a) = demo_uplink(peer_a);
    let (_probe_b, uplink_b) = demo_uplink(peer_b);
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), vec![uplink_a, uplink_b]);
    let workers = vec![pinned(peer_a, "alpha"), pinned(peer_b, "beta")];
    let deck = test_host(io, workers, Some(peer_b));
    let (host, mut cx) = open(deck);
    wait("beta-count-0", || shown(&host, &mut cx), counts("Count: 0"));
    let frame = shown(&host, &mut cx);
    assert_eq!(frame.workers().len(), 2, "case=two-rail-entries");
    assert_eq!(frame.title_bar().worker_title(), "beta", "case=selected");
    let active: Vec<_> = frame
        .workers()
        .iter()
        .filter(|worker| worker.active())
        .map(|worker| worker.title())
        .collect();
    assert_eq!(active, ["beta"], "case=one-active");

    let id_a = worker_of(peer_a);
    select_worker(&host, &mut cx, &id_a);
    // Select A explicitly because the host started with B selected.
    wait(
        "alpha-count-0",
        || shown(&host, &mut cx),
        counts("Count: 0"),
    );
    click_increment(&host, &mut cx);
    wait(
        "alpha-count-1",
        || shown(&host, &mut cx),
        counts("Count: 1"),
    );
    click_increment(&host, &mut cx);
    wait(
        "alpha-count-2",
        || shown(&host, &mut cx),
        counts("Count: 2"),
    );

    select_worker(&host, &mut cx, &id_a);
    select_worker(&host, &mut cx, &worker_of(peer_b));
    wait(
        "beta-initial-zero",
        || shown(&host, &mut cx),
        counts("Count: 0"),
    );
    // Worker B is still actionable after switching: the click routes to its
    // session, never to worker A's session or model state.
    click_increment(&host, &mut cx);
    wait("beta-count-1", || shown(&host, &mut cx), counts("Count: 1"));
    select_worker(&host, &mut cx, &id_a);
    wait("alpha-kept-2", || shown(&host, &mut cx), counts("Count: 2"));
}

#[test]
fn closing_one_worker_connection_keeps_the_other_and_rebinds_after_redial() {
    let peer_a = peer(21);
    let peer_b = peer(22);
    let first_a = demo_worker::connect().expect("first demo worker");
    let probe_a = RpcConn::new(first_a.conn().clone());
    let second_a = demo_worker::connect().expect("second demo worker");
    let (gate_tx, gate_rx) = oneshot::channel();
    let uplink_a = redial_uplink(peer_a, first_a, second_a, gate_rx);
    let (_probe_b, uplink_b) = demo_uplink(peer_b);
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), vec![uplink_a, uplink_b]);
    let workers = vec![pinned(peer_a, "alpha"), pinned(peer_b, "beta")];
    let deck = test_host(io, workers, Some(peer_a));
    let (host, mut cx) = open(deck);
    wait(
        "alpha-count-0",
        || shown(&host, &mut cx),
        counts("Count: 0"),
    );
    click_increment(&host, &mut cx);
    wait(
        "alpha-count-1",
        || shown(&host, &mut cx),
        counts("Count: 1"),
    );

    probe_a.close(CloseReason::Done);
    let offline_frame = wait("alpha-offline", || shown(&host, &mut cx), offline);
    assert_eq!(
        shown_count(&offline_frame).as_deref(),
        Some("Count: 1"),
        "case=shown-kept-while-offline"
    );
    let beta = offline_frame
        .workers()
        .iter()
        .find(|entry| entry.id() == &worker_of(peer_b))
        .expect("beta rail entry");
    assert!(
        matches!(beta.link(), LinkState::Connected { .. }),
        "case=other-worker-unaffected"
    );

    gate_tx.send(()).expect("redial gate receiver waits");
    wait(
        "alpha-rebound",
        || shown(&host, &mut cx),
        |frame| matches!(placement(frame).link(), LinkState::Connected { .. }),
    );
    assert!(
        host.read_with(&cx, |host, _| host.is_worker_bound(&worker_of(peer_a))),
        "case=bound"
    );
    wait(
        "alpha-new-state",
        || shown(&host, &mut cx),
        counts("Count: 0"),
    );
}

/// Writes a deck config with zero pins and returns its data dir, config, and
/// local identity.
fn zero_pin_deck_dir() -> (tempfile::TempDir, Config, NodeId) {
    let dir = tempfile::tempdir().expect("temp dir");
    let key = load_or_create_identity(dir.path()).expect("identity");
    let config = Config::new(Role::Deck, Vec::new(), None).expect("deck config");
    save_config(dir.path(), &config).expect("save config");
    (dir, config, key.node_id())
}

/// The worker payload of a worker key, name, and direct endpoint.
fn worker_payload(seed: u8, name: &str, port: u16) -> (NodeId, String, Config) {
    let key = NodeKey::from_seed([seed; 32]);
    let chain = Chain::direct(format!("203.0.113.9:{port}").parse().expect("endpoint"));
    let config =
        Config::new(Role::Worker, vec![chain], Some(name.to_owned())).expect("worker config");
    let payload = render_config_payload(&config, &key);
    (key.node_id(), payload, config)
}

fn open_dialog<C>(host: &Entity<DeckHost<C>>, cx: &mut VisualTestContext) -> ShellFrame
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let (delivery, frame) = send(host, cx, chrome(ChromeInput::OpenAddWorker));
    assert_eq!(delivery, Delivery::Accepted, "case=open-dialog");
    frame
}

fn submit_payload<C>(
    host: &Entity<DeckHost<C>>,
    cx: &mut VisualTestContext,
    payload: &str,
) -> (Delivery, ShellFrame)
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    send(
        host,
        cx,
        chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: payload.to_owned(),
        }),
    )
}

fn dialog_error(frame: &ShellFrame) -> Option<&'static str> {
    match frame.add_worker() {
        AddWorkerFrame::Dialog(dialog) => match dialog.phase() {
            AddWorkerPhase::Failed { code } => Some(code),
            _ => None,
        },
        AddWorkerFrame::Closed => None,
    }
}

/// Wakes the parked worker test thread.
struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Runs `future` to completion on the calling worker thread.
fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
            return output;
        }
        thread::park_timeout(ROUND_SLEEP);
    }
}

// PP-74: the deck host serves its embedded package to the worker's pull.
#[test]
fn the_worker_pulls_the_embedded_demo_package_from_the_deck() {
    let (pulled_tx, pulled) = sync_channel(1);
    let rpc = demo_worker::spawn_worker(move |rpc| {
        let request = encode_canonical(&GetRequest {
            id: CANONICAL_PACKAGE_ID.to_owned(),
        });
        let answer = block_on(rpc.unary_call_bytes(METHOD_GET, &request));
        pulled_tx.send(answer.ok()).expect("test waits");
    })
    .expect("worker thread starts");
    let (deck, _probe) = deck_over(rpc);
    let (_host, cx) = open(deck);
    for _ in 0..MAX_ROUNDS {
        cx.run_until_parked();
        if let Ok(answer) = pulled.try_recv() {
            let bytes = answer.expect("pkg.get answered");
            let response: GetResponse = decode_canonical(&bytes).expect("canonical answer");
            assert_eq!(
                response,
                GetResponse::Ok(PACKAGE_BYTES.to_vec()),
                "case=served"
            );
            return;
        }
        thread::sleep(ROUND_SLEEP);
    }
    panic!("case=pull timed out");
}

#[test]
fn the_worker_pulls_the_embedded_terminal_package_from_the_deck() {
    let terminal_id = lattice_terminal_package::CANONICAL_PACKAGE_ID.trim();
    let (pulled_tx, pulled) = sync_channel(1);
    let rpc = demo_worker::spawn_worker(move |rpc| {
        let request = encode_canonical(&GetRequest {
            id: terminal_id.to_owned(),
        });
        let answer = block_on(rpc.unary_call_bytes(METHOD_GET, &request));
        pulled_tx.send(answer.ok()).expect("test waits");
    })
    .expect("worker thread starts");
    let (deck, _probe) = deck_over(rpc);
    let (_host, cx) = open(deck);
    for _ in 0..MAX_ROUNDS {
        cx.run_until_parked();
        if let Ok(answer) = pulled.try_recv() {
            let bytes = answer.expect("pkg.get answered");
            let response: GetResponse = decode_canonical(&bytes).expect("canonical answer");
            assert_eq!(
                response,
                GetResponse::Ok(lattice_terminal_package::PACKAGE_BYTES.to_vec()),
                "case=terminal-served"
            );
            return;
        }
        thread::sleep(ROUND_SLEEP);
    }
    panic!("case=pull timed out");
}

#[test]
fn the_worker_pulls_the_embedded_files_package_from_the_deck() {
    let files_id = lattice_files_package::CANONICAL_PACKAGE_ID.trim();
    let (pulled_tx, pulled) = sync_channel(1);
    let rpc = demo_worker::spawn_worker(move |rpc| {
        let request = encode_canonical(&GetRequest {
            id: files_id.to_owned(),
        });
        let answer = block_on(rpc.unary_call_bytes(METHOD_GET, &request));
        pulled_tx.send(answer.ok()).expect("test waits");
    })
    .expect("worker thread starts");
    let (deck, _probe) = deck_over(rpc);
    let (_host, cx) = open(deck);
    for _ in 0..MAX_ROUNDS {
        cx.run_until_parked();
        if let Ok(answer) = pulled.try_recv() {
            let bytes = answer.expect("pkg.get answered");
            let response: GetResponse = decode_canonical(&bytes).expect("canonical answer");
            assert_eq!(
                response,
                GetResponse::Ok(lattice_files_package::PACKAGE_BYTES.to_vec()),
                "case=files-served"
            );
            return;
        }
        thread::sleep(ROUND_SLEEP);
    }
    panic!("case=pull timed out");
}

/// Renders the running deck offscreen through the `wgpu` headless renderer
/// and writes the R4 proof screenshots into `$LATTICE_DECK_CAPTURE`.
#[test]
#[ignore = "needs a Vulkan driver; run with LATTICE_DECK_CAPTURE=<dir> -- --ignored"]
fn headless_capture() {
    let dir = PathBuf::from(
        std::env::var_os("LATTICE_DECK_CAPTURE").expect("LATTICE_DECK_CAPTURE names a directory"),
    );
    std::fs::create_dir_all(&dir).expect("capture directory is writable");
    let text = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("sans-serif"));
    let mut cx = HeadlessAppContext::with_platform(
        text,
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        lattice_deck_gpui::fonts::register_fonts(cx.text_system())
            .expect("bundled OpenMono Nerd fonts load");
    });
    let (deck, probe) = connect();
    let host = cx.update(|cx| host::start(deck, cx));
    let window = cx
        .open_window(size(px(1280.0), px(800.0)), |_, cx| {
            cx.new(|cx| host::deck_view(&host, cx))
        })
        .expect("headless window opens");
    let frame = |cx: &mut HeadlessAppContext| {
        cx.run_until_parked();
        cx.update(|cx| host.read(cx).shown().clone())
    };
    wait("count-0", || frame(&mut cx), counts("Count: 0"));

    let press = ShellInput::Viewer(ViewerInput::new(
        demo_iid(),
        ShellSurface::Main,
        KEY_INCREMENT,
        InputEvent::Press,
    ));
    let (delivery, _) = cx.update(|cx| host.update(cx, |host, cx| host.input(press, cx)));
    assert_eq!(delivery, Delivery::Accepted);
    wait("count-1", || frame(&mut cx), counts("Count: 1"));
    let image = cx
        .capture_screenshot(window.into())
        .expect("headless renderer");
    image
        .save(dir.join("r4-2026-12-13-deck-wasm-demo-count-1.png"))
        .expect("png is writable");

    // The connection ends as a lost link does; the deck shows it offline.
    probe.close(CloseReason::Done);
    wait("offline", || frame(&mut cx), offline);
    let image = cx
        .capture_screenshot(window.into())
        .expect("headless renderer");
    image
        .save(dir.join("r4-2026-12-13-deck-wasm-demo-offline.png"))
        .expect("png is writable");
}
