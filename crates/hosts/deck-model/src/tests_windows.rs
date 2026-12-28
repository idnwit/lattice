//! Detached windows (`docs/specs/ui/14-windows.md`).

use lattice_input_events::InputEvent;
use lattice_sync_state::{Node, ObjectNode};
use lattice_workspace::InstanceId;

use crate::{
    AppPickerEntry, AppPickerFrame, AppPickerTarget, ChromeInput, DeckInputError, DeckModel,
    DestructiveConfirmFrame, DestructiveTarget, LinkPath, LinkState, RenameFrame, RenameTarget,
    ShellFrame, ShellSurface, ViewerInput, WindowKey, WorkerConfig, WorkerId,
};

const PROJECT: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";
const IID: &str = "0123456789abcdef0123456789abcdef";
const SECOND_IID: &str = "00112233445566778899aabbccddeeff";
const SHARED_IID: &str = "fedcba9876543210fedcba9876543210";

fn object(type_name: &str, fields: &[(&str, Node)]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .iter()
            .map(|(name, node)| ((*name).to_owned(), node.clone()))
            .collect(),
    })
}

/// A tab titled like its id; each placement is `(id, instance)`.
fn tab(id: &str, placements: &[(&str, &str)]) -> Node {
    let placements = placements
        .iter()
        .map(|(id, iid)| {
            object(
                "placement",
                &[
                    ("id", Node::string(id)),
                    ("instance", Node::string(iid)),
                    ("surface", Node::string("main")),
                ],
            )
        })
        .collect();
    object(
        "tab",
        &[
            ("id", Node::string(id)),
            ("title", Node::string(id)),
            ("placements", Node::List(placements)),
        ],
    )
}

fn session(id: &str, tabs: Vec<Node>) -> Node {
    object(
        "session",
        &[
            ("id", Node::string(id)),
            ("project", Node::string(PROJECT)),
            ("title", Node::string(id)),
            ("tabs", Node::List(tabs)),
        ],
    )
}

fn workspace(sessions: Vec<Node>) -> Node {
    object("workspace", &[("sessions", Node::List(sessions))])
}

/// Session `s1` with tabs `t1` (two panes) and `t2`, and session `s2` with
/// `t3`; `t2` and `t3` show one instance (WSPC-35).
fn full_workspace() -> Node {
    workspace(vec![
        session(
            "s1",
            vec![
                tab("t1", &[("p1", IID), ("p1b", SECOND_IID)]),
                tab("t2", &[("p2", SHARED_IID)]),
            ],
        ),
        session("s2", vec![tab("t3", &[("p3", SHARED_IID)])]),
    ])
}

fn worker(id: &str) -> WorkerId {
    WorkerId::new(id).expect("worker id")
}

fn instance(id: &str) -> InstanceId {
    InstanceId::new(id).expect("instance id")
}

fn model() -> DeckModel {
    let mut model = DeckModel::default();
    for id in ["a", "b"] {
        let link = LinkState::Connected {
            path: LinkPath::Direct,
            rtt_ms: 1,
        };
        model.upsert_worker(WorkerConfig::new(worker(id), id, link));
        model
            .ingest_workspace(&worker(id), &full_workspace())
            .expect("workspace");
    }
    model.set_picker_entries(vec![AppPickerEntry::new("terminal", "Terminal")]);
    model
}

fn session_window(of: &str, id: &str) -> WindowKey {
    WindowKey::Session {
        worker: worker(of),
        id: id.to_owned(),
    }
}

fn tab_window(of: &str, id: &str) -> WindowKey {
    WindowKey::Tab {
        worker: worker(of),
        id: id.to_owned(),
    }
}

fn detach(model: &mut DeckModel, from: &WindowKey, window: &WindowKey) {
    model
        .route_chrome_in(from, ChromeInput::OpenInNewWindow(window.clone()))
        .expect("detaches");
}

fn select_tab(of: &str, id: &str) -> ChromeInput {
    ChromeInput::SelectTab {
        worker: worker(of),
        tab_id: id.to_owned(),
    }
}

fn focus(id: &str) -> ChromeInput {
    ChromeInput::FocusPlacement {
        placement_id: id.to_owned(),
    }
}

fn frame(model: &mut DeckModel, window: &WindowKey) -> ShellFrame {
    model.window_frame(window).expect("window is open")
}

fn active_tab(frame: &ShellFrame) -> Option<&str> {
    frame.workspace().active_tab().map(|tab| tab.id())
}

fn focused(frame: &ShellFrame) -> Option<&str> {
    let tab = frame.workspace().active_tab()?;
    let mut panes = tab.placements().iter();
    panes
        .find(|placement| placement.focused())
        .map(|placement| placement.id())
}

fn windows(model: &DeckModel) -> Vec<WindowKey> {
    model.detached_windows().cloned().collect()
}

#[test]
fn wn_18_19_windows_select_independently_across_workers() {
    let mut model = model();
    let main = WindowKey::Main;
    let on_a = session_window("a", "s1");
    detach(&mut model, &main, &on_a);
    model
        .route_chrome_in(&on_a, select_tab("a", "t2"))
        .expect("selects");
    model
        .route_chrome_in(&main, ChromeInput::SelectWorker(worker("b")))
        .expect("selects");
    let on_b = tab_window("b", "t3");
    detach(&mut model, &main, &on_b);

    let shown = frame(&mut model, &on_a);
    assert_eq!(shown.title_bar().worker_title(), "a", "case=worker kept");
    assert_eq!(active_tab(&shown), Some("t2"), "case=own tab");
    assert_eq!(active_tab(&frame(&mut model, &on_b)), Some("t3"));
    let shown = frame(&mut model, &main);
    assert_eq!(shown.title_bar().worker_title(), "b", "case=main worker");
    assert_eq!(shown.window_title(), None, "case=main title");
    assert_eq!(active_tab(&shown), Some("t1"), "case=main tab");
    model
        .route_chrome_in(&main, ChromeInput::SelectWorker(worker("a")))
        .expect("selects");
    assert_eq!(
        active_tab(&frame(&mut model, &main)),
        Some("t1"),
        "case=tab selected in the session window stays there"
    );
}

#[test]
fn wn_18_21_each_window_has_its_own_pane_focus() {
    let mut model = model();
    let main = WindowKey::Main;
    model.route_chrome_in(&main, focus("p1b")).expect("focuses");
    let own = tab_window("a", "t1");
    detach(&mut model, &main, &own);
    assert_eq!(focused(&frame(&mut model, &own)), Some("p1b"), "case=kept");
    assert_eq!(focused(&frame(&mut model, &main)), None, "case=placeholder");

    let other = tab_window("a", "t2");
    detach(&mut model, &main, &other);
    assert_eq!(
        focused(&frame(&mut model, &other)),
        Some("p2"),
        "case=first"
    );
    model.route_chrome_in(&own, focus("p1")).expect("focuses");
    assert_eq!(focused(&frame(&mut model, &own)), Some("p1"));
    assert_eq!(focused(&frame(&mut model, &other)), Some("p2"));
}

#[test]
fn wn_8_12_every_other_place_shows_the_placeholder() {
    let mut model = model();
    let main = WindowKey::Main;
    let of_tab = tab_window("a", "t1");
    let of_session = session_window("a", "s1");
    // Per step: main's session, main's tab `t1`, the session window's `t1`.
    let places = |model: &mut DeckModel| {
        let at = |frame: ShellFrame| {
            let session = &frame.workspace().sessions()[0];
            (session.elsewhere(), session.tabs()[0].elsewhere())
        };
        let shown = at(frame(model, &main));
        let own = model.window_frame(&session_window("a", "s1")).map(at);
        (shown, own)
    };
    assert_eq!(places(&mut model), ((false, false), None), "case=docked");
    detach(&mut model, &main, &of_tab);
    assert_eq!(places(&mut model), ((false, true), None), "case=tab");
    detach(&mut model, &main, &of_session);
    assert_eq!(
        places(&mut model),
        ((true, true), Some((false, true))),
        "case=the tab keeps its window"
    );
    model.bring_back(&of_session);
    assert_eq!(
        places(&mut model),
        ((false, true), None),
        "case=session back"
    );
    model.bring_back(&of_tab);
    assert_eq!(places(&mut model), ((false, false), None), "case=all back");
}

#[test]
fn wn_4_19_a_detached_window_refuses_what_only_main_offers() {
    let mut model = model();
    let of_session = session_window("a", "s1");
    let of_tab = tab_window("a", "t1");
    detach(&mut model, &WindowKey::Main, &of_session);
    detach(&mut model, &of_session, &of_tab);
    let picker = ChromeInput::OpenAppPicker(AppPickerTarget::new_tab("s1".to_owned()));
    let other_session = ChromeInput::SelectSession {
        worker: worker("a"),
        session_id: "s2".to_owned(),
    };
    for (chrome, in_session) in [
        (ChromeInput::SelectWorker(worker("b")), false),
        (other_session, false),
        (ChromeInput::OpenAddWorker, false),
        (ChromeInput::OpenProjectCreate, false),
        (select_tab("a", "t2"), true),
        (picker, true),
    ] {
        let refused = Err(DeckInputError::UnknownChromeTarget);
        assert_eq!(
            model.route_chrome_in(&of_tab, chrome.clone()),
            refused,
            "{chrome:?}"
        );
        let got = model.route_chrome_in(&of_session, chrome.clone());
        assert_eq!(got.is_ok(), in_session, "case={chrome:?}");
    }
}

#[test]
fn removed_content_closes_its_window_and_a_lost_link_does_not() {
    let mut model = model();
    let gone_tab = tab_window("a", "t2");
    let gone_session = session_window("a", "s2");
    let kept = tab_window("a", "t1");
    let elsewhere = tab_window("b", "t2");
    for window in [&gone_tab, &gone_session, &kept] {
        detach(&mut model, &WindowKey::Main, window);
    }
    model
        .route_chrome_in(&WindowKey::Main, ChromeInput::SelectWorker(worker("b")))
        .expect("selects");
    detach(&mut model, &WindowKey::Main, &elsewhere);
    let offline = LinkState::Offline {
        code: "reliable.unreachable",
    };
    model.set_link(&worker("a"), offline).expect("known worker");
    assert_eq!(windows(&model).len(), 4, "case=link lost");

    let left = workspace(vec![session("s1", vec![tab("t1", &[("p1", IID)])])]);
    model
        .ingest_workspace(&worker("a"), &left)
        .expect("ingests");
    assert_eq!(windows(&model), [kept, elsewhere], "case=removed");
}

#[test]
fn wn_24_25_a_dialog_belongs_to_the_window_that_opened_it() {
    let mut model = model();
    let own = tab_window("a", "t1");
    detach(&mut model, &WindowKey::Main, &own);
    let rename = ChromeInput::OpenRename(RenameTarget::Tab {
        id: "t1".to_owned(),
    });
    model.route_chrome_in(&own, rename).expect("opens");
    let is_open = |frame: &ShellFrame| *frame.rename() != RenameFrame::Closed;
    assert!(is_open(&frame(&mut model, &own)), "case=owner");
    assert!(!is_open(&frame(&mut model, &WindowKey::Main)), "case=main");
    assert_eq!(
        model.route_chrome_in(&WindowKey::Main, ChromeInput::CloseRename),
        Err(DeckInputError::UnknownChromeTarget),
        "case=answered elsewhere"
    );

    let target = DestructiveTarget::Tab {
        id: "t2".to_owned(),
    };
    let confirm = ChromeInput::OpenDestructiveConfirm(target);
    model
        .route_chrome_in(&WindowKey::Main, confirm)
        .expect("opens");
    assert!(!is_open(&frame(&mut model, &own)), "case=replaced");
    let shown = frame(&mut model, &WindowKey::Main);
    assert_ne!(
        *shown.destructive_confirm(),
        DestructiveConfirmFrame::Closed
    );
}

/// The new dialog replaces the open one only when it really opens.
#[test]
fn wn_25_a_refused_dialog_leaves_the_one_of_another_window_open() {
    let absent = || "absent".to_owned();
    let mut model = model();
    let own = tab_window("a", "t1");
    detach(&mut model, &WindowKey::Main, &own);
    let rename = ChromeInput::OpenRename(RenameTarget::Tab {
        id: "t1".to_owned(),
    });
    model.route_chrome_in(&own, rename.clone()).expect("opens");
    let before = frame(&mut model, &own);
    for refused in [
        ChromeInput::OpenAppPicker(AppPickerTarget::new_tab(absent())),
        ChromeInput::OpenRename(RenameTarget::Tab { id: absent() }),
        ChromeInput::OpenDestructiveConfirm(DestructiveTarget::Tab { id: absent() }),
    ] {
        let got = model.route_chrome_in(&WindowKey::Main, refused.clone());
        assert_eq!(got, Err(DeckInputError::UnknownChromeTarget));
        assert_eq!(frame(&mut model, &own), before, "case={refused:?}");
    }
    model
        .route_chrome_in(&WindowKey::Main, rename)
        .expect("opens");
    let is_open = |frame: ShellFrame| *frame.rename() != RenameFrame::Closed;
    assert!(is_open(frame(&mut model, &WindowKey::Main)), "case=same");
    assert!(!is_open(frame(&mut model, &own)), "case=same target moves");
}

#[test]
fn wn_26_a_dialog_closes_with_its_window() {
    let gone = workspace(vec![session("s2", vec![tab("t3", &[])])]);
    for removed in [false, true] {
        let mut model = model();
        let own = session_window("a", "s1");
        detach(&mut model, &WindowKey::Main, &own);
        let picker = ChromeInput::OpenAppPicker(AppPickerTarget::new_tab("s1".to_owned()));
        model.route_chrome_in(&own, picker).expect("opens");
        if removed {
            model
                .ingest_workspace(&worker("a"), &gone)
                .expect("ingests");
        } else {
            model.bring_back(&own);
        }
        // The unmasked frame: hidden in the main window is not closed.
        let main = model.shell_frame();
        assert_eq!(*main.app_picker(), AppPickerFrame::Closed, "case={removed}");
    }
}

#[test]
fn wn_27_a_created_tab_becomes_active_where_the_picker_was_opened() {
    for closed in [false, true] {
        let mut model = model();
        let own = session_window("a", "s1");
        detach(&mut model, &WindowKey::Main, &own);
        let picker = ChromeInput::OpenAppPicker(AppPickerTarget::new_tab("s1".to_owned()));
        model.route_chrome_in(&own, picker).expect("opens");
        let submit = ChromeInput::SubmitAppPickerEntry {
            app: "terminal".to_owned(),
        };
        model.route_chrome_in(&own, submit).expect("submits");
        if closed {
            model.bring_back(&own);
        }
        model.report_app_picker_created(&worker("a"), Some("t2"));
        let shown = model.window_frame(&own);
        let want = (!closed).then_some("t2");
        assert_eq!(shown.as_ref().and_then(active_tab), want, "case={closed}");
        let main = frame(&mut model, &WindowKey::Main);
        assert_eq!(active_tab(&main), Some("t1"), "case={closed}");
    }
}

#[test]
fn wn_13_bringing_back_changes_no_selection() {
    let mut model = model();
    let main = WindowKey::Main;
    model.route_chrome_in(&main, focus("p1b")).expect("focuses");
    let of_session = session_window("a", "s1");
    let of_tab = tab_window("a", "t2");
    detach(&mut model, &main, &of_session);
    let before = frame(&mut model, &of_session);
    detach(&mut model, &of_session, &of_tab);
    model.bring_back(&of_tab);
    assert_eq!(frame(&mut model, &of_session), before, "case=tab");

    model
        .route_chrome_in(&of_session, select_tab("a", "t2"))
        .expect("selects");
    model.bring_back(&of_session);
    let shown = frame(&mut model, &main);
    assert_eq!(active_tab(&shown), Some("t1"), "case=session");
    assert_eq!(focused(&shown), Some("p1b"), "case=pane");
}

#[test]
fn wn_28_only_the_latest_active_window_sends_a_shared_terminal_size() {
    let mut model = model();
    let first = tab_window("a", "t2");
    let second = tab_window("a", "t3");
    detach(&mut model, &WindowKey::Main, &first);
    detach(&mut model, &WindowKey::Main, &second);
    model.activate_window(&first);
    let input = |event| ViewerInput::new(instance(SHARED_IID), ShellSurface::Main, "term", event);
    let resize = input(InputEvent::Resize { cols: 80, rows: 24 });
    let withheld = |model: &DeckModel, on: &str| {
        [&first, &second].map(|window| model.withholds_resize(window, &worker(on), &resize))
    };
    assert_eq!(withheld(&model, "a"), [false, true], "case=never active");
    model.activate_window(&second);
    assert_eq!(withheld(&model, "a"), [true, false], "case=newest");
    model.activate_window(&first);
    assert_eq!(withheld(&model, "a"), [false, true], "case=activated");
    model.activate_window(&WindowKey::Main);
    assert_eq!(
        withheld(&model, "a"),
        [false, true],
        "case=main shows neither"
    );
    assert_eq!(withheld(&model, "b"), [false, false], "case=other worker");
    model.bring_back(&first);
    assert!(!withheld(&model, "a")[1], "case=one left");
    let text = input(InputEvent::Paste {
        text: "x".to_owned(),
    });
    model.activate_window(&second);
    assert!(
        !model.withholds_resize(&first, &worker("a"), &text),
        "case=input"
    );
}

#[test]
fn ef_34_each_window_has_its_own_focused_placement() {
    let mut model = model();
    model
        .route_chrome_in(&WindowKey::Main, focus("p1"))
        .expect("focuses");
    let own = tab_window("a", "t2");
    detach(&mut model, &WindowKey::Main, &own);
    let (first, shared) = (instance(IID), instance(SHARED_IID));
    for (window, on, iid, want) in [
        (&WindowKey::Main, "a", &first, Some("p1")),
        (&WindowKey::Main, "a", &shared, None),
        (&WindowKey::Main, "b", &first, None),
        (&own, "a", &shared, Some("p2")),
        (&own, "a", &first, None),
        (&own, "b", &shared, None),
    ] {
        let got = model.focused_placement(window, &worker(on), iid);
        assert_eq!(got, want, "case={window:?} {on} {iid:?}");
    }
    detach(&mut model, &WindowKey::Main, &tab_window("a", "t1"));
    let got = model.focused_placement(&WindowKey::Main, &worker("a"), &first);
    assert_eq!(got, None, "case=behind a placeholder");
}

#[test]
fn unknown_content_is_not_detached() {
    let mut model = model();
    for window in [
        WindowKey::Main,
        tab_window("a", "absent"),
        session_window("absent", "s1"),
    ] {
        let open = ChromeInput::OpenInNewWindow(window.clone());
        let got = model.route_chrome_in(&WindowKey::Main, open);
        assert_eq!(got, Err(DeckInputError::UnknownChromeTarget), "{window:?}");
    }
    assert!(windows(&model).is_empty());
}
