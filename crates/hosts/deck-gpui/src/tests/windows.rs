//! Detached windows of one deck view (`docs/specs/ui/14-windows.md`).

use std::rc::Rc;
use std::sync::mpsc::{Receiver, sync_channel};

use gpui::{Keystroke, ScrollDelta, ScrollEvent, TouchPhase, point, px};
use lattice_deck_model::{
    AppPickerEntry, AppPickerTarget, ChromeInput, DestructiveTarget, RenameTarget, ShellInput,
    WindowKey,
};
use lattice_view_tree::Widget;

use super::ux::{right_click, set_linux_platform};
use super::{Harness, chrome};
use crate::describe::terminal::cell_metrics;
use crate::fixtures::{
    FIXTURE_PROJECT, Fixture, IIDS, apply_v1_tree, session_of, tab_of, terminal_nodes, worker,
    workspace_of,
};
use crate::render::chrome::{ADD_WORKER_OPEN_SCOPE, STATUS_BAR_SELECTOR};
use crate::render::context_menu::CONTEXT_MENU_WINDOW_SELECTOR;
use crate::render::moved::{BRING_BACK_SCOPE, MOVED_SELECTOR};
use crate::render::rename::OVERLAY_SELECTOR as RENAME_OVERLAY_SELECTOR;
use crate::render::settings::SETTINGS_VIEW_SELECTOR;
use crate::shortcuts::Action;
use crate::{AppSettings, ScrollSpeed};

const PANE: &str = "header:placement-0";
const TAB_BAR: &str = "chrome:tab-bar";

/// `session-1` with `tab-1` (a terminal) and `tab-2`.
fn fixture() -> Fixture {
    let mut fixture = Fixture::new(&[(0, Some("running")), (1, Some("running"))]);
    fixture.ingest_workspace(&workspace_of(vec![session_of(
        "session-1",
        FIXTURE_PROJECT,
        "First",
        vec![
            tab_of("tab-1", "One", &[("placement-0", IIDS[0])]),
            tab_of("tab-2", "Two", &[("placement-1", IIDS[1])]),
        ],
    )]));
    fixture.projects(&[(FIXTURE_PROJECT, "Demo project", "/work/demo", 1.0)]);
    fixture.v1_tree(0, terminal_nodes());
    let entry = AppPickerEntry::new("terminal", "Terminal");
    fixture.model.set_picker_entries(vec![entry]);
    fixture
}

fn session_window() -> WindowKey {
    WindowKey::Session {
        worker: worker(),
        id: "session-1".to_owned(),
    }
}

fn tab_window(id: &str) -> WindowKey {
    WindowKey::Tab {
        worker: worker(),
        id: id.to_owned(),
    }
}

fn harness(window: WindowKey) -> Harness {
    let mut harness = Harness::in_window(fixture(), window);
    set_linux_platform(&mut harness);
    let _startup = harness.drain();
    harness
}

fn open(window: WindowKey) -> ShellInput {
    chrome(ChromeInput::OpenInNewWindow(window))
}

fn back(window: WindowKey) -> ShellInput {
    chrome(ChromeInput::BringBack(window))
}

/// The chrome inputs since the last drain; a shown terminal also resizes.
fn drain_chrome(harness: &Harness) -> Vec<ShellInput> {
    let mut inputs = harness.drain();
    inputs.retain(|input| matches!(input, ShellInput::Chrome(_)));
    inputs
}

#[test]
fn wn_3_4_a_detached_window_shows_only_its_content_and_status() {
    for (window, tab_bar, title) in [
        (session_window(), true, "First — b1"),
        (tab_window("tab-1"), false, "One — b1"),
    ] {
        let mut harness = harness(window.clone());
        assert!(harness.rendered(PANE), "case={window:?}:pane");
        assert_eq!(harness.rendered(TAB_BAR), tab_bar, "case={window:?}:bar");
        assert!(
            !harness.rendered(ADD_WORKER_OPEN_SCOPE),
            "case={window:?}:rail"
        );
        assert!(!harness.rendered(MOVED_SELECTOR), "case={window:?}:moved");
        let got = harness.cx.window_title();
        assert_eq!(got.as_deref(), Some(title), "case={window:?}:title");
        assert!(harness.rendered(STATUS_BAR_SELECTOR), "case={window:?}");
    }
    assert!(
        harness(WindowKey::Main).rendered(ADD_WORKER_OPEN_SCOPE),
        "case=main"
    );
}

#[test]
fn wn_8_9_10_the_placeholder_brings_content_back() {
    for (window, tab_bar) in [(session_window(), false), (tab_window("tab-1"), true)] {
        let mut harness = harness(WindowKey::Main);
        let detach = window.clone();
        harness.model.update(&mut harness.cx, |model, _| {
            model
                .route_input(open(detach))
                .expect("the fixture has the content");
        });
        harness.sync();
        assert!(harness.rendered(MOVED_SELECTOR), "case={window:?}");
        assert!(!harness.rendered(PANE), "case={window:?}:moved, not copied");
        assert_eq!(harness.rendered(TAB_BAR), tab_bar, "case={window:?}:bar");
        harness.click(BRING_BACK_SCOPE);
        assert_eq!(drain_chrome(&harness), [back(window.clone())]);
        assert!(harness.rendered(PANE), "case={window:?}:back");
    }
}

#[test]
fn wn_15_menus_offer_the_window_item_and_then_bring_back() {
    for (row, window) in [
        ("tab:tab-1", tab_window("tab-1")),
        ("session:session-1", session_window()),
    ] {
        let mut harness = harness(WindowKey::Main);
        for (label, want) in [
            ("Open in new window", open(window.clone())),
            ("Bring back", back(window.clone())),
        ] {
            right_click(&mut harness, row);
            assert!(harness.a11y_json().contains(label), "case={row}:{label}");
            harness.click(CONTEXT_MENU_WINDOW_SELECTOR);
            assert_eq!(drain_chrome(&harness), [want], "case={row}:{label}");
        }
        right_click(&mut harness, "project:5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a");
        assert!(!harness.rendered(CONTEXT_MENU_WINDOW_SELECTOR));
    }
}

#[test]
fn wn_15_16_the_shortcut_moves_the_active_tab_out_and_back() {
    let tab = tab_window("tab-1");
    for window in [WindowKey::Main, session_window()] {
        let mut harness = harness(window.clone());
        for want in [open(tab.clone()), back(tab.clone())] {
            harness.press("ctrl-shift-o");
            harness.cx.run_until_parked();
            assert_eq!(drain_chrome(&harness), [want], "case={window:?}");
        }
    }
    let mut own = harness(tab.clone());
    own.press("ctrl-shift-o");
    assert_eq!(drain_chrome(&own), [back(tab)], "case=tab window");

    let mut main = harness(WindowKey::Main);
    main.press("ctrl-shift-,");
    main.cx.run_until_parked();
    main.press("ctrl-shift-o");
    assert_eq!(drain_chrome(&main), [], "case=settings");
}

#[test]
fn wn_16_the_shortcut_on_a_session_placeholder_brings_the_session_back() {
    let mut harness = harness(WindowKey::Main);
    right_click(&mut harness, "session:session-1");
    harness.click(CONTEXT_MENU_WINDOW_SELECTOR);
    let _opened = harness.drain();
    harness.press("ctrl-shift-t");
    assert_eq!(drain_chrome(&harness), [], "case=no tab bar here");
    harness.press("ctrl-shift-o");
    assert_eq!(drain_chrome(&harness), [back(session_window())]);
}

#[test]
fn wn_5_main_only_shortcuts_do_nothing_in_a_detached_window() {
    let mut own = harness(tab_window("tab-1"));
    for chord in ["ctrl-shift-,", "ctrl-shift-b", "ctrl-shift-t"] {
        own.press(chord);
        own.cx.run_until_parked();
        assert_eq!(drain_chrome(&own), [], "case={chord}");
        assert!(!own.rendered(SETTINGS_VIEW_SELECTOR), "case={chord}");
        assert!(own.rendered(PANE), "case={chord}");
    }
    let mut session = harness(session_window());
    session.press("ctrl-shift-t");
    let picker = ChromeInput::OpenAppPicker(AppPickerTarget::new_tab("session-1".to_owned()));
    assert_eq!(drain_chrome(&session), [chrome(picker)], "case=session");
}

/// Force kill has no target on a placeholder; an open menu still names one
/// (PSA-20).
#[test]
fn wn_5_force_kill_does_nothing_on_a_placeholder() {
    for (row, window) in [
        ("tab:tab-1", tab_window("tab-1")),
        ("session:session-1", session_window()),
    ] {
        let mut harness = harness(WindowKey::Main);
        right_click(&mut harness, row);
        harness.click(CONTEXT_MENU_WINDOW_SELECTOR);
        assert_eq!(drain_chrome(&harness), [open(window.clone())]);
        harness.press("ctrl-alt-shift-w");
        assert_eq!(drain_chrome(&harness), [], "case={row}");
    }
    let kill = |id: &str| {
        let id = id.to_owned();
        chrome(ChromeInput::OpenDestructiveConfirm(
            DestructiveTarget::TabKill { id },
        ))
    };
    let mut main = harness(WindowKey::Main);
    right_click(&mut main, "tab:tab-1");
    main.click(CONTEXT_MENU_WINDOW_SELECTOR);
    right_click(&mut main, "tab:tab-1");
    let _menu = main.drain();
    main.press("ctrl-alt-shift-w");
    assert_eq!(drain_chrome(&main), [kill("tab-1")], "case=menu");
    let mut own = harness(tab_window("tab-1"));
    own.press("ctrl-alt-shift-w");
    assert_eq!(drain_chrome(&own), [kill("tab-1")], "case=own window");
}

#[test]
fn wn_24_a_dialog_opens_inside_the_detached_window() {
    let mut harness = harness(session_window());
    let rename = ChromeInput::OpenRename(RenameTarget::Tab {
        id: "tab-1".to_owned(),
    });
    let owner = session_window();
    harness.model.update(&mut harness.cx, |model, _| {
        model.route_chrome_in(&owner, rename).expect("opens");
    });
    harness.sync();
    assert!(harness.rendered(RENAME_OVERLAY_SELECTOR));
}

/// The resizes since the last drain.
fn resizes(harness: &Harness) -> usize {
    let inputs = harness.drain();
    let is_resize = |input: &&ShellInput| match input {
        ShellInput::Viewer(input) => format!("{input:?}").contains("Resize"),
        ShellInput::Chrome(_) => false,
    };
    inputs.iter().filter(is_resize).count()
}

#[test]
fn wn_29_an_activated_window_sends_a_size_the_terminal_does_not_have() {
    let mut harness = harness(tab_window("tab-1"));
    harness.click(PANE);
    let _first = resizes(&harness);
    for active in 0..2 {
        harness.cx.deactivate_window();
        harness.cx.run_until_parked();
        assert_eq!(resizes(&harness), 0, "case=background {active}");
        harness.cx.update(|window, _| window.activate_window());
        harness.cx.run_until_parked();
        assert_eq!(resizes(&harness), 1, "case=active again {active}");
    }
}

/// The platform may activate a window before it draws it.
#[test]
fn the_host_hears_every_activation_and_a_window_active_at_its_first_render() {
    for active in [false, true] {
        let mut model = fixture().model;
        let frame = model.window_frame(&WindowKey::Main).expect("main");
        let mut app = gpui::TestAppContext::single();
        let window = app.add_window(|_, _| gpui::Empty);
        let mut cx = gpui::VisualTestContext::from_window(window.into(), &app);
        if active {
            cx.update(|window, _| window.activate_window());
            cx.run_until_parked();
        }
        let (sender, heard) = sync_channel(4);
        let sink = Rc::new(|_: ShellInput, _: &mut gpui::App| crate::SinkReply {
            delivery: crate::Delivery::Accepted,
            frame: None,
        });
        cx.update(|window, cx| {
            window.replace_root(cx, |_, _| {
                crate::DeckView::new(frame, sink)
                    .with_activation(Rc::new(move |_| sender.try_send(()).expect("room")))
            });
        });
        cx.run_until_parked();
        assert_eq!(heard.try_iter().count(), usize::from(active), "case=first");
        cx.deactivate_window();
        cx.run_until_parked();
        assert_eq!(heard.try_iter().count(), 0, "case=background");
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert_eq!(heard.try_iter().count(), 1, "case=active");
    }
}

/// `tab-1` and `tab-2` show one terminal in two windows (WSPC-35); this is
/// the window of `tab-1`.
#[test]
fn wn_30_only_the_latest_active_window_answers_a_size_change() {
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    let tab = |id: &str, placement: &str| tab_of(id, id, &[(placement, IIDS[0])]);
    let tabs = vec![tab("tab-1", "placement-0"), tab("tab-2", "placement-1")];
    let session = session_of("session-1", FIXTURE_PROJECT, "First", tabs);
    fixture.ingest_workspace(&workspace_of(vec![session]));
    fixture.v1_tree(0, terminal_nodes());
    let (own, other) = (tab_window("tab-1"), tab_window("tab-2"));
    let opened = fixture.model.route_input(open(other.clone()));
    opened.expect("the fixture has the tab");
    let mut harness = Harness::in_window(fixture, own.clone());
    harness.click(PANE);
    let _first = resizes(&harness);
    for (cols, active, answers) in [(9, &other, 0), (10, &own, 1)] {
        let mut nodes = terminal_nodes();
        let Widget::Terminal { cols: shown, .. } = &mut nodes[0].widget else {
            panic!("the fixture is a terminal");
        };
        *shown = cols;
        harness.model.update(&mut harness.cx, |model, _| {
            model.activate_window(active);
            apply_v1_tree(model, 0, nodes);
        });
        harness.sync();
        assert_eq!(resizes(&harness), answers, "case={active:?}");
    }
}

/// A second window of the app of `main` that shows `tab-1` and follows it.
fn follower(main: &mut Harness) -> (gpui::VisualTestContext, Receiver<ShellInput>) {
    let followed = main.view.clone();
    let (sender, inputs) = sync_channel(super::SINK_CAPACITY);
    let own = main.model.update(&mut main.cx, |model, _| {
        model.route_input(open(tab_window("tab-1"))).expect("opens");
        model.window_frame(&tab_window("tab-1")).expect("is open")
    });
    let mut app = main.cx.cx.clone();
    let window = app.add_window(|_, cx| {
        let sink = Rc::new(move |input: ShellInput, _: &mut gpui::App| {
            sender.try_send(input).expect("room");
            crate::SinkReply {
                delivery: crate::Delivery::Accepted,
                frame: None,
            }
        });
        crate::DeckView::new(own, sink).following(&followed, cx)
    });
    let cx = gpui::VisualTestContext::from_window(window.into(), &app);
    cx.run_until_parked();
    (cx, inputs)
}

#[test]
fn wn_23_a_detached_view_follows_the_shortcuts_of_the_main_view() {
    let mut main = harness(WindowKey::Main);
    let source = main.view.clone();
    let (mut cx, inputs) = follower(&mut main);
    main.cx.update(|window, cx| {
        source.update(cx, |view, cx| {
            let pressed = Keystroke::parse("ctrl-alt-shift-y").expect("keystroke");
            view.start_recording(Action::OpenInNewWindow, cx);
            assert!(view.record_key(&pressed, window, cx), "the chord is bound");
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-shift-o");
    cx.simulate_keystrokes("ctrl-alt-shift-y");
    let moves: Vec<_> = inputs
        .try_iter()
        .filter(|input| matches!(input, ShellInput::Chrome(_)))
        .collect();
    assert_eq!(moves, [back(tab_window("tab-1"))]);
}

/// The speed at first, and after a change in the settings of the main window.
#[test]
fn wn_23_a_detached_view_follows_the_scroll_speed_of_the_main_view() {
    let mut main = harness(WindowKey::Main);
    let set_speed = |main: &mut Harness, percent| {
        let speed = ScrollSpeed::try_new(percent).expect("nonzero speed");
        let page = AppSettings::new(Vec::new(), speed, false);
        let unused = page.clone();
        main.view.update(&mut main.cx, |view, cx| {
            view.set_app_settings(page, Rc::new(move |_, _, _| unused.clone()));
            cx.notify();
        });
    };
    set_speed(&mut main, 200);
    let (mut cx, inputs) = follower(&mut main);
    for (percent, wheels) in [(200, 2), (100, 1)] {
        set_speed(&mut main, percent);
        cx.run_until_parked();
        let terminal = cx.debug_bounds("main:terminal").expect("terminal renders");
        let _before = inputs.try_iter().count();
        let row = cell_metrics(13).cell_h;
        cx.simulate_event(ScrollEvent {
            position: terminal.origin + point(px(4.0), px(4.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(row))),
            touch_phase: TouchPhase::Moved,
            ..ScrollEvent::default()
        });
        cx.run_until_parked();
        let inputs = inputs.try_iter();
        let sent = inputs.filter(|input| format!("{input:?}").contains("Wheel"));
        assert_eq!(sent.count(), wheels, "case={percent}");
    }
}
