//! Detached windows over a real host (`docs/specs/ui/14-windows.md`).

use std::sync::Arc;
use std::sync::mpsc::sync_channel;

use gpui::{AnyWindowHandle, NoopTextSystem, size};
use lattice_deck_model::WindowKey;
use lattice_sync_state::{Node, ObjectNode};

use super::*;
use crate::fixtures::{FIXTURE_PROJECT, workspace};

const BRING_BACK: &str = "chrome:moved-bring-back";

type Host = Entity<DeckHost<MemoryConn>>;

fn object(type_name: &str, fields: &[(&str, Node)]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .iter()
            .map(|(name, node)| ((*name).to_owned(), node.clone()))
            .collect(),
    })
}

/// `session-1` with one tab per id; each shows the demo instance (WSPC-35).
fn workspace_with(tabs: &[&str]) -> Node {
    let tabs = tabs
        .iter()
        .map(|id| {
            let placement = object(
                "placement",
                &[
                    ("id", Node::string(&format!("pane-{id}"))),
                    ("instance", Node::string(demo_iid().as_str())),
                    ("surface", Node::string("main")),
                ],
            );
            object(
                "tab",
                &[
                    ("id", Node::string(id)),
                    ("title", Node::string(id)),
                    ("placements", Node::List(vec![placement])),
                ],
            )
        })
        .collect();
    let session = object(
        "session",
        &[
            ("id", Node::string("session-1")),
            ("project", Node::string(FIXTURE_PROJECT)),
            ("title", Node::string("Demo session")),
            ("tabs", Node::List(tabs)),
        ],
    );
    object("workspace", &[("sessions", Node::List(vec![session]))])
}

fn offline_worker() -> WorkerId {
    worker_of(peer(11))
}

/// A deck whose one worker never answers, with tabs `one` and `two`.
fn offline_host() -> DeckHost<MemoryConn> {
    let peer_a = peer(11);
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), vec![pending_uplink(peer_a)]);
    test_host(io, vec![pinned(peer_a, "alpha")], None)
}

fn ingest(host: &Host, app: &mut VisualTestContext, root: &Node) {
    host.update(app, |host, cx| {
        host.test_sync_workspace(&offline_worker(), root, cx);
    });
    app.run_until_parked();
}

fn offline_deck() -> (Host, VisualTestContext) {
    let (host, mut cx) = open(offline_host());
    ingest(&host, &mut cx, &workspace_with(&["one", "two"]));
    (host, cx)
}

fn tab_of(worker: &WorkerId, id: &str) -> WindowKey {
    WindowKey::Tab {
        worker: worker.clone(),
        id: id.to_owned(),
    }
}

fn tab(id: &str) -> WindowKey {
    tab_of(&offline_worker(), id)
}

fn session() -> WindowKey {
    WindowKey::Session {
        worker: offline_worker(),
        id: "session-1".to_owned(),
    }
}

/// Sends `chrome` as made in `from`, and settles every window.
fn act(host: &Host, cx: &mut VisualTestContext, from: &WindowKey, chrome: ChromeInput) -> Delivery {
    let delivery = host.update(cx, |host, cx| {
        host.window_input(from, ShellInput::Chrome(chrome), cx)
    });
    cx.run_until_parked();
    delivery
}

/// Detaches `window` from the main one and returns its OS window.
fn detach(host: &Host, cx: &mut VisualTestContext, window: &WindowKey) -> VisualTestContext {
    detach_from(host, cx, &WindowKey::Main, window)
}

fn detach_from(
    host: &Host,
    cx: &mut VisualTestContext,
    from: &WindowKey,
    window: &WindowKey,
) -> VisualTestContext {
    let before = cx.windows();
    let open = ChromeInput::OpenInNewWindow(window.clone());
    assert_eq!(act(host, cx, from, open), Delivery::Accepted);
    let opened: Vec<AnyWindowHandle> = cx
        .windows()
        .into_iter()
        .filter(|window| !before.contains(window))
        .collect();
    let [opened] = opened.as_slice() else {
        panic!("one window opens: {opened:?}");
    };
    VisualTestContext::from_window(*opened, cx)
}

fn detached(host: &Host, cx: &mut VisualTestContext) -> Vec<WindowKey> {
    host.update(cx, |host, _| {
        host.model().detached_windows().cloned().collect()
    })
}

/// Closes the OS window as the user does.
fn close(window: &mut VisualTestContext) {
    window.update(|window, _| window.remove_window());
    window.run_until_parked();
}

#[test]
fn wn_2_a_tab_moves_out_and_back_offline() {
    let (host, mut main) = offline_deck();
    assert!(main.debug_bounds("header:pane-one").is_some());
    let mut own = detach(&host, &mut main, &tab("one"));
    assert_eq!(own.window_title().as_deref(), Some("one — alpha"));
    assert!(own.debug_bounds("header:pane-one").is_some(), "case=moved");
    assert!(
        main.debug_bounds("header:pane-one").is_none(),
        "case=not copied"
    );

    let button = main.debug_bounds(BRING_BACK).expect("placeholder");
    main.simulate_click(button.center(), Modifiers::none());
    main.run_until_parked();
    assert_eq!(main.windows().len(), 1, "case=window closed");
    assert!(main.debug_bounds("header:pane-one").is_some(), "case=back");
}

#[test]
fn closing_a_detached_window_brings_its_content_back() {
    let (host, mut main) = offline_deck();
    let mut own = detach(&host, &mut main, &session());
    close(&mut own);
    assert_eq!(detached(&host, &mut main), []);
    assert!(main.debug_bounds("header:pane-one").is_some(), "case=back");
    detach(&host, &mut main, &session());
    assert_eq!(main.windows().len(), 2, "case=detaches again");
}

/// Both ways back: the tab returns to the session window, which returns to
/// the main one.
#[test]
fn wn_11_a_tab_of_a_session_window_gets_its_own_window() {
    const PANE: &str = "header:pane-one";
    let (host, mut main) = offline_deck();
    let mut of_session = detach(&host, &mut main, &session());
    assert!(of_session.debug_bounds(PANE).is_some(), "case=session");
    let mut of_tab = detach_from(&host, &mut main, &session(), &tab("one"));
    assert_eq!(main.windows().len(), 3);
    assert_eq!(of_tab.window_title().as_deref(), Some("one — alpha"));
    let mut shown = || [&mut main, &mut of_session, &mut of_tab].map(|cx| cx.debug_bounds(PANE));
    assert!(
        matches!(shown(), [None, None, Some(_)]),
        "case=only its own"
    );
    close(&mut of_tab);
    assert!(of_session.debug_bounds(PANE).is_some(), "case=tab back");
    assert!(main.debug_bounds(PANE).is_none(), "case=session stays out");
}

/// The platform opens a window behind the others: the main one stays the one
/// that sends sizes.
#[test]
fn wn_28_a_window_opened_in_the_background_withholds_nothing() {
    let (host, mut main) = offline_deck();
    main.update(|window, _| window.activate_window());
    main.run_until_parked();
    let (one, two) = (tab("one"), tab("two"));
    let focus = ChromeInput::FocusPlacement {
        placement_id: "pane-one".to_owned(),
    };
    act(&host, &mut main, &WindowKey::Main, focus);
    let _own = detach(&host, &mut main, &two);
    let event = InputEvent::Resize { cols: 80, rows: 24 };
    let resize = ViewerInput::new(demo_iid(), ShellSurface::Main, KEY_INCREMENT, event);
    let withheld = host.update(&mut main, |host, _| {
        let model = host.model();
        [&WindowKey::Main, &one, &two]
            .map(|window| model.withholds_resize(window, &offline_worker(), &resize))
    });
    assert_eq!(withheld, [false, true, true]);
}

#[test]
fn wn_16_the_shortcut_brings_a_tab_back_from_its_own_window() {
    let (host, mut main) = offline_deck();
    let mut own = detach(&host, &mut main, &tab("one"));
    let mac = own.update(|_, cx| cx.platform_info().is_mac());
    own.simulate_keystrokes(if mac { "cmd-shift-o" } else { "ctrl-shift-o" });
    main.run_until_parked();
    assert_eq!(main.windows().len(), 1);
    assert_eq!(detached(&host, &mut main), []);
}

#[test]
fn removed_content_closes_the_os_window() {
    let (host, mut main) = offline_deck();
    let _one = detach(&host, &mut main, &tab("one"));
    let _two = detach(&host, &mut main, &tab("two"));
    ingest(&host, &mut main, &workspace_with(&["two"]));
    assert_eq!(detached(&host, &mut main), [tab("two")]);
    assert_eq!(main.windows().len(), 2);
}

/// Two live demo workers; the main window shows `beta`.
#[test]
fn wn_19_20_a_window_keeps_its_worker_and_sends_input_there() {
    let (peer_a, peer_b) = (peer(11), peer(12));
    let (_probe_a, uplink_a) = demo_uplink(peer_a);
    let (_probe_b, uplink_b) = demo_uplink(peer_b);
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), vec![uplink_a, uplink_b]);
    let workers = vec![pinned(peer_a, "alpha"), pinned(peer_b, "beta")];
    let (host, mut main) = open(test_host(io, workers, Some(peer_a)));
    wait("alpha-0", || shown(&host, &mut main), counts("Count: 0"));
    let on_alpha = tab_of(&worker_of(peer_a), "tab-1");
    let mut own = detach(&host, &mut main, &on_alpha);
    let select = ChromeInput::SelectWorker(worker_of(peer_b));
    act(&host, &mut main, &WindowKey::Main, select);
    wait("beta-0", || shown(&host, &mut main), counts("Count: 0"));

    let button = own.debug_bounds(INCREMENT).expect("the window shows alpha");
    own.simulate_click(button.center(), Modifiers::none());
    let in_window = |main: &mut VisualTestContext| {
        main.run_until_parked();
        host.update(main, |host, _| {
            let frame = host.model().window_frame(&on_alpha);
            frame.expect("the window stays open")
        })
    };
    let frame = wait("alpha-1", || in_window(&mut main), counts("Count: 1"));
    assert_eq!(frame.title_bar().worker_title(), "alpha");
    let frame = shown(&host, &mut main);
    assert_eq!(
        shown_count(&frame).as_deref(),
        Some("Count: 0"),
        "case=beta"
    );
}

#[test]
fn ef_34_only_the_active_window_lets_its_focused_pane_copy() {
    let (host, mut main) = offline_deck();
    let mut own = detach(&host, &mut main, &tab("one"));
    let copy = |main: &mut VisualTestContext, text: &str| {
        host.update(main, |host, cx| host.viewer_copies(demo_iid(), text, cx));
        main.run_until_parked();
        main.read_from_clipboard().and_then(|item| item.text())
    };
    main.update(|window, _| window.activate_window());
    main.run_until_parked();
    assert_eq!(copy(&mut main, "main"), None, "case=its window is behind");
    own.update(|window, _| window.activate_window());
    own.run_until_parked();
    assert_eq!(copy(&mut main, "own").as_deref(), Some("own"));
    own.deactivate_window();
    assert_eq!(copy(&mut main, "none").as_deref(), Some("own"));
}

/// The demo has no terminal, so a resize that is not withheld is refused with
/// a notice, and a withheld one leaves no trace.
#[test]
fn wn_28_the_host_withholds_the_size_of_a_window_that_was_active_earlier() {
    let (deck, _probe) = connect();
    let (host, mut main) = open(deck);
    wait("ready", || shown(&host, &mut main), counts("Count: 0"));
    let worker = worker_of(NodeId::from_bytes(WORKER_NODE));
    host.update(&mut main, |host, cx| {
        host.test_sync_workspace(&worker, &workspace_with(&["one", "two"]), cx);
    });
    let (one, two) = (tab_of(&worker, "one"), tab_of(&worker, "two"));
    let mut first = detach(&host, &mut main, &one);
    let mut second = detach(&host, &mut main, &two);
    let mut resize = |from: &WindowKey| {
        let input = ViewerInput::new(
            demo_iid(),
            ShellSurface::Main,
            KEY_INCREMENT,
            InputEvent::Resize { cols: 80, rows: 24 },
        );
        host.update(&mut main, |host, cx| {
            let (_, frame) = host.input(from, ShellInput::Viewer(input), cx);
            let frame = frame.expect("window is open");
            let tab = frame.workspace().active_tab().expect("active tab");
            let noticed = tab.placements()[0].notice().is_some();
            let dismiss = ChromeInput::DismissNotice {
                instance: demo_iid(),
            };
            host.input(from, ShellInput::Chrome(dismiss), cx);
            noticed
        })
    };
    for (active, passes) in [(&mut second, &two), (&mut first, &one)] {
        active.deactivate_window();
        active.update(|window, _| window.activate_window());
        active.run_until_parked();
        for from in [&one, &two] {
            assert_eq!(
                resize(from),
                from == passes,
                "case={passes:?} from {from:?}"
            );
        }
    }
}

/// The platform opens only the main window. The log test runs this too.
#[test]
pub(super) fn content_comes_back_when_its_window_cannot_open() {
    let (allow, allowed) = sync_channel(1);
    allow.try_send(()).expect("room for one window");
    let factory = move || match allowed.try_recv() {
        Ok(()) => Ok(None),
        Err(_) => Err(std::io::Error::other("no display").into()),
    };
    let text = Arc::new(NoopTextSystem::new());
    let mut cx = HeadlessAppContext::with_platform(text, Arc::new(()), factory);
    let host = cx.update(|cx| host::start(offline_host(), cx));
    cx.open_window(size(px(800.0), px(600.0)), |_, cx| {
        cx.new(|cx| host::deck_view(&host, cx))
    })
    .expect("the main window opens");
    let count = |cx: &mut HeadlessAppContext| {
        cx.update(|cx| host.update(cx, |host, _| host.model().detached_windows().count()))
    };
    cx.update(|cx| {
        host.update(cx, |host, cx| {
            host.test_ingest_workspace(&offline_worker(), &workspace());
            let open = ChromeInput::OpenInNewWindow(tab("tab-1"));
            let (delivery, _) = host.main_input(ShellInput::Chrome(open), cx);
            assert_eq!(delivery, Delivery::Accepted);
        });
    });
    assert_eq!(count(&mut cx), 1, "case=asked for");
    cx.run_until_parked();
    assert_eq!(count(&mut cx), 0, "case=back");
}

#[test]
fn dk_26_only_the_main_window_quits_the_deck() {
    let (host, mut main) = offline_deck();
    let handle = main.update(|window, _| window.window_handle());
    let (quit, quits) = sync_channel(2);
    main.update(|_, cx| {
        host::when_closed(handle, move |_| quit.try_send(()).expect("room"), cx);
    });
    let mut own = detach(&host, &mut main, &tab("one"));
    close(&mut own);
    assert_eq!(quits.try_iter().count(), 0, "case=detached");
    let _own = detach(&host, &mut main, &tab("one"));
    close(&mut main);
    assert_eq!(quits.try_iter().count(), 1, "case=main");
}
