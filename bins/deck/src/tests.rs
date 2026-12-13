//! Binary-level tests: the GPUI deck over the real demo worker, with the real
//! WASM viewer and runner. Every wait is bounded.

use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use gpui::{
    AppContext as _, Entity, HeadlessAppContext, Modifiers, TestAppContext, VisualTestContext, px,
    size,
};
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{
    LinkState, PlacementContent, PlacementFrame, ShellFrame, ShellInput, ShellSurface, ViewerInput,
};
use lattice_demo_common::{KEY_COUNT, KEY_INCREMENT};
use lattice_input_events::InputEvent;
use lattice_reliable_contract::CloseReason;
use lattice_reliable_memory::MemoryConn;
use lattice_rpc::RpcConn;
use lattice_view_tree::Widget;

use crate::demo_worker::{self, demo_iid};
use crate::host::{self, DeckHost};

/// Upper bound of wait rounds; one round parks the GPUI test scheduler and
/// sleeps `ROUND_SLEEP` for the worker thread.
const MAX_ROUNDS: usize = 20_000;
const ROUND_SLEEP: Duration = Duration::from_micros(200);

/// Selector of the demo increment button on the main surface.
const INCREMENT: &str = "main:demo.increment";

/// A connected deck: the host, its link watch, and a connection probe.
fn connect() -> (DeckHost, RpcConn<MemoryConn>, RpcConn<MemoryConn>) {
    deck_over(demo_worker::connect().expect("demo worker starts"))
}

fn deck_over(rpc: RpcConn<MemoryConn>) -> (DeckHost, RpcConn<MemoryConn>, RpcConn<MemoryConn>) {
    let watch = RpcConn::new(rpc.conn().clone());
    let probe = RpcConn::new(rpc.conn().clone());
    let deck = DeckHost::new(rpc).expect("deck host builds");
    (deck, watch, probe)
}

/// A test window over a started host; returns the shown-frame reader inputs.
fn open(deck: DeckHost, watch: RpcConn<MemoryConn>) -> (Entity<DeckHost>, VisualTestContext) {
    let mut app = TestAppContext::single();
    let host: Entity<DeckHost> = app.update(|cx| host::start(deck, watch, cx));
    let window = app.add_window(|_, cx| host::deck_view(&host, cx));
    let cx = VisualTestContext::from_window(window.into(), &app);
    (host, cx)
}

/// The frame the view shows, after the scheduler parks.
fn shown(host: &Entity<DeckHost>, cx: &mut VisualTestContext) -> ShellFrame {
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
    let (deck, watch, _probe) = connect();
    let (host, mut cx) = open(deck, watch);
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
    let (deck, watch, probe) = connect();
    let (host, mut cx) = open(deck, watch);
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
    let (deck, watch, _probe) = deck_over(rpc);
    let (host, mut cx) = open(deck, watch);
    wait("offline", || shown(&host, &mut cx), offline);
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
    let (deck, watch, probe) = connect();
    let host = cx.update(|cx| host::start(deck, watch, cx));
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
