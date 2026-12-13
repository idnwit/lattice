//! Binary-level tests: the GPUI deck over the real demo worker, with the real
//! WASM viewer and runner. Every wait is bounded.

mod node;

use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::Duration;

use gpui::{
    AppContext as _, Entity, HeadlessAppContext, Modifiers, TestAppContext, VisualTestContext, px,
    size,
};
use lattice_app_package::{
    GetRequest, GetResponse, METHOD_GET, decode_canonical, encode_canonical,
};
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{
    LinkState, PlacementContent, PlacementFrame, ShellFrame, ShellInput, ShellSurface, ViewerInput,
    WorkerId,
};
use lattice_demo_common::{KEY_COUNT, KEY_INCREMENT};
use lattice_demo_package::{CANONICAL_PACKAGE_ID, PACKAGE_BYTES};
use lattice_input_events::InputEvent;
use lattice_link_contract::{NodeId, PathKind, PeerState};
use lattice_node::{PeerStatus, StatusMap};
use lattice_reliable_contract::{CloseReason, ReliableConn};
use lattice_reliable_memory::MemoryConn;
use lattice_rpc::RpcConn;
use lattice_view_tree::Widget;
use tokio::sync::watch;

use crate::demo_worker::{self, WORKER_NODE};
use crate::fixtures::demo_iid;
use crate::host::{self, DeckHost};
use crate::uplink::{DialFuture, Uplink};

/// Upper bound of wait rounds; one round parks the GPUI test scheduler and
/// sleeps `ROUND_SLEEP` for the worker thread.
const MAX_ROUNDS: usize = 20_000;
const ROUND_SLEEP: Duration = Duration::from_micros(200);

/// Selector of the demo increment button on the main surface.
const INCREMENT: &str = "main:demo.increment";

/// Worker id and title of the in-process demo worker in the deck chrome.
const DEMO_WORKER: &str = "demo-worker";

/// An unbound deck host, its memory uplink, and a connection probe.
fn connect() -> (
    DeckHost<MemoryConn>,
    Uplink<MemoryConn>,
    RpcConn<MemoryConn>,
) {
    deck_over(demo_worker::connect().expect("demo worker starts"))
}

fn deck_over(
    rpc: RpcConn<MemoryConn>,
) -> (
    DeckHost<MemoryConn>,
    Uplink<MemoryConn>,
    RpcConn<MemoryConn>,
) {
    let probe = RpcConn::new(rpc.conn().clone());
    let worker = WorkerId::new(DEMO_WORKER).expect("bounded worker id");
    let deck = DeckHost::new(worker, DEMO_WORKER, "relay").expect("deck host builds");
    (deck, memory_uplink(rpc), probe)
}

/// The in-process pair has one direct path and nothing measures it: the
/// uplink yields `rpc` once, then never again, with a fixed `up` status.
fn memory_uplink(rpc: RpcConn<MemoryConn>) -> Uplink<MemoryConn> {
    let peer = NodeId::from_bytes(WORKER_NODE);
    let status = PeerStatus {
        state: Some(PeerState::Up),
        path: Some(PathKind::Direct),
        rtt: Some(Duration::ZERO),
    };
    let (_status_tx, status_rx) = watch::channel(StatusMap::from([(peer, status)]));
    let mut once = Some(rpc);
    Uplink {
        peer,
        dial: Box::new(move || -> DialFuture<MemoryConn> {
            match once.take() {
                Some(rpc) => Box::pin(async move { Ok(rpc) }),
                None => Box::pin(std::future::pending()),
            }
        }),
        status: status_rx,
    }
}

/// A test window over a started host.
fn open<C>(deck: DeckHost<C>, uplink: Uplink<C>) -> (Entity<DeckHost<C>>, VisualTestContext)
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let mut app = TestAppContext::single();
    let host: Entity<DeckHost<C>> = app.update(|cx| host::start(deck, uplink, cx));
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

fn placement(frame: &ShellFrame) -> &PlacementFrame {
    &frame.workspace().sessions()[0].tabs()[0].placements()[0]
}

/// The demo count text, when the placement is ready.
fn shown_count(frame: &ShellFrame) -> Option<String> {
    let PlacementContent::Ready { nodes, .. } = placement(frame).content() else {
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
    placement(frame).link() == &CLOSED
}

/// Runs `step` and checks the host frame until `done`, at most `MAX_ROUNDS`.
fn wait(case: &str, mut step: impl FnMut() -> ShellFrame, done: impl Fn(&ShellFrame) -> bool) {
    let mut last = None;
    for _ in 0..MAX_ROUNDS {
        let frame = step();
        if done(&frame) {
            return;
        }
        last = Some(frame);
        thread::sleep(ROUND_SLEEP);
    }
    let last = last.expect("at least one round");
    panic!(
        "case={case} timed out: count={:?} notice={:?}",
        shown_count(&last),
        placement(&last).notice()
    );
}

#[test]
fn a_click_on_increment_reaches_the_worker_and_shows_count_1() {
    let (deck, uplink, _probe) = connect();
    let (host, mut cx) = open(deck, uplink);
    wait("count-0", || shown(&host, &mut cx), counts("Count: 0"));

    let bounds = cx.debug_bounds(INCREMENT).expect("increment is rendered");
    cx.simulate_click(bounds.center(), Modifiers::none());
    wait("count-1", || shown(&host, &mut cx), counts("Count: 1"));
    assert!(
        placement(&shown(&host, &mut cx)).notice().is_none(),
        "case=no-refusal"
    );
}

#[test]
fn a_closed_connection_shows_the_worker_offline_with_its_code() {
    let (deck, uplink, probe) = connect();
    let (host, mut cx) = open(deck, uplink);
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
    let (deck, uplink, _probe) = deck_over(rpc);
    let (host, mut cx) = open(deck, uplink);
    wait("offline", || shown(&host, &mut cx), offline);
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
    let (deck, uplink, _probe) = deck_over(rpc);
    let (_host, cx) = open(deck, uplink);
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
    let (deck, uplink, probe) = connect();
    let host = cx.update(|cx| host::start(deck, uplink, cx));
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
