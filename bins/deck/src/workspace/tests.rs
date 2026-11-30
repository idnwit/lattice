use super::*;

fn app(name: &str) -> App {
    App {
        id: format!("dev.lattice.{}", name.to_lowercase()),
        name: name.to_owned(),
    }
}

fn id(s: &str) -> PaneId {
    s.parse().unwrap()
}

fn content(ws: &Workspace, pane: &str) -> Option<Content> {
    ws.pane(id(pane)).map(|p| p.content.clone())
}

#[test]
fn plus_opens_a_tab_that_creates_and_a_split_opens_a_focused_picker() {
    let mut ws = Workspace::default();
    assert_eq!(ws.new_tab(app("Terminal")), Some(id("1.1")));
    assert_eq!(
        content(&ws, "1.1"),
        Some(Content::Starting(app("Terminal")))
    );
    assert_eq!(ws.split(Axis::Row), Some(id("1.2")));
    assert_eq!(content(&ws, "1.2"), Some(Content::Picker));
    assert_eq!(ws.tab().map(|t| t.focused), Some(id("1.2")));

    assert!(ws.pick(id("1.2"), app("Echo")));
    assert!(!ws.pick(id("1.2"), app("Echo")), "only a picker picks");
    assert!(ws.created(id("1.2"), 7));
    let live = Content::Live {
        app: app("Echo"),
        iid: 7,
        seen: false,
        failed: false,
    };
    assert_eq!(content(&ws, "1.2"), Some(live));

    assert_eq!(ws.new_tab(app("Echo")), Some(id("2.1")));
    assert_eq!(ws.active, 1);
    ws.focus(id("1.1"));
    assert_eq!(ws.active, 0);
}

#[test]
fn closing_asks_only_for_a_live_pane_and_waits_for_the_worker() {
    let mut ws = Workspace::default();
    ws.new_tab(app("Terminal"));
    ws.created(id("1.1"), 3);
    ws.split(Axis::Column);
    assert_eq!(
        ws.ask_close(),
        CloseAsk::Closed,
        "an empty pane closes at once"
    );
    assert_eq!(ws.tab().map(|t| t.root.leaves().len()), Some(1));

    assert_eq!(ws.ask_close(), CloseAsk::Confirm);
    assert_eq!(ws.confirming, Some(id("1.1")));
    ws.cancel_close();
    assert_eq!(ws.ask_close(), CloseAsk::Confirm);
    assert_eq!(ws.confirm_close(), Some(3));
    assert!(matches!(
        content(&ws, "1.1"),
        Some(Content::Closing { iid: 3, .. })
    ));

    ws.instances(&[(3, InstancePhase::Running)]);
    assert_eq!(ws.tabs.len(), 1, "still closing");
    ws.instances(&[]);
    assert!(ws.tabs.is_empty(), "the last pane took its tab");
}

#[test]
fn a_live_pane_goes_when_its_instance_leaves_the_list_after_being_seen() {
    let mut ws = Workspace::default();
    ws.new_tab(app("Terminal"));
    ws.created(id("1.1"), 5);
    ws.instances(&[]);
    assert_eq!(
        ws.tabs.len(),
        1,
        "a list from before the create does not close it"
    );
    ws.instances(&[(5, InstancePhase::Running)]);
    ws.instances(&[]);
    assert!(ws.tabs.is_empty(), "the shell exited");
}

/// Behavior 16–18: a failed instance keeps its pane; only the user closes it.
#[test]
fn a_failed_instance_keeps_its_pane_until_the_user_closes_it() {
    let mut ws = Workspace::default();
    ws.new_tab(app("Terminal"));
    ws.created(id("1.1"), 4);
    ws.instances(&[(4, InstancePhase::Running)]);
    for _ in 0..2 {
        ws.instances(&[(4, InstancePhase::Failed)]);
        assert!(
            matches!(
                content(&ws, "1.1"),
                Some(Content::Live { failed: true, .. })
            ),
            "still shown, as failed"
        );
    }
    assert_eq!(ws.ask_close(), CloseAsk::Confirm, "the user closes it");
    assert_eq!(ws.confirm_close(), Some(4));
    ws.instances(&[(4, InstancePhase::Closing)]);
    assert_eq!(ws.tabs.len(), 1, "still closing");
    ws.instances(&[]);
    assert!(ws.tabs.is_empty());
}

#[test]
fn a_create_for_a_pane_that_went_away_is_refused() {
    let mut ws = Workspace::default();
    ws.new_tab(app("Echo"));
    ws.split(Axis::Row);
    ws.pick(id("1.2"), app("Echo"));
    ws.remove(id("1.2"));
    assert!(!ws.created(id("1.2"), 9), "the link closes the orphan");
    ws.failed(id("1.1"), "worker.package_unavailable".to_owned());
    assert!(matches!(content(&ws, "1.1"), Some(Content::Failed { .. })));
    assert_eq!(ws.ask_close(), CloseAsk::Closed);
    assert!(ws.tabs.is_empty());
}

#[test]
fn next_pane_wraps_and_removing_the_focused_pane_refocuses() {
    let mut ws = Workspace::default();
    ws.new_tab(app("Echo"));
    ws.split(Axis::Row);
    ws.split(Axis::Row);
    let focused = |ws: &Workspace| ws.tab().map(|t| t.focused.to_string());
    assert_eq!(focused(&ws).as_deref(), Some("1.3"));
    ws.next_pane();
    assert_eq!(focused(&ws).as_deref(), Some("1.1"));
    ws.next_pane();
    assert_eq!(focused(&ws).as_deref(), Some("1.2"));
    ws.remove(id("1.3"));
    assert_eq!(focused(&ws).as_deref(), Some("1.2"), "another pane went");
    ws.remove(id("1.2"));
    assert_eq!(focused(&ws).as_deref(), Some("1.1"));
}

fn running(iid: u64, name: &str) -> (u64, InstancePhase, App) {
    (iid, InstancePhase::Running, app(name))
}

fn shown(ws: &Workspace) -> Vec<(String, Option<u64>)> {
    ws.tabs
        .iter()
        .flat_map(|t| t.root.leaves().into_iter().map(|p| (t.name.clone(), p)))
        .map(|(name, p)| match &p.content {
            Content::Live { iid, .. } | Content::Closing { iid, .. } => (name, Some(*iid)),
            _ => (name, None),
        })
        .collect()
}

/// Rules 20, 21, 25: a fresh deck shows each running instance in its own tab, in iid order.
#[test]
fn a_fresh_deck_reattaches_each_running_instance_in_its_own_tab() {
    let mut ws = Workspace::default();
    let opened = ws.reattach(&[running(4, "Terminal"), running(2, "Terminal")]);
    assert_eq!(opened, [(id("1.1"), 2), (id("2.1"), 4)]);
    assert_eq!(
        shown(&ws),
        [
            ("Terminal".to_owned(), Some(2)),
            ("Terminal".to_owned(), Some(4))
        ]
    );
    assert_eq!(ws.active, 0, "the first reattached tab is active");
    let live = Content::Live {
        app: app("Terminal"),
        iid: 2,
        seen: true,
        failed: false,
    };
    assert_eq!(content(&ws, "1.1"), Some(live));
}

/// Rule 22: a reconnect reattaches nothing already shown.
#[test]
fn a_reconnect_does_not_duplicate_a_reattached_instance() {
    let mut ws = Workspace::default();
    let listed = [running(1, "Terminal"), running(2, "Echo")];
    ws.reattach(&listed);
    ws.select(1);
    assert!(ws.reattach(&listed).is_empty());
    assert_eq!(ws.tabs.len(), 2);
    let more = [
        running(1, "Terminal"),
        running(2, "Echo"),
        running(3, "Echo"),
    ];
    assert_eq!(ws.reattach(&more), [(id("3.1"), 3)]);
    assert_eq!(ws.active, 1, "reattach keeps the active tab");
}

/// Rules 22, 23: an instance this deck created or is closing is not duplicated; a
/// `closing` instance is skipped; a `failed` one opens marked failed.
#[test]
fn an_instance_this_deck_shows_is_not_reattached() {
    let mut ws = Workspace::default();
    ws.new_tab(app("Terminal"));
    ws.created(id("1.1"), 5);
    ws.split(Axis::Row);
    ws.pick(id("1.2"), app("Echo"));
    ws.created(id("1.2"), 6);
    ws.focus(id("1.2"));
    ws.ask_close();
    ws.confirm_close();
    let listed = [
        running(5, "Terminal"),
        (6, InstancePhase::Closing, app("Echo")),
        (7, InstancePhase::Closing, app("Echo")),
        (8, InstancePhase::Failed, app("Terminal")),
    ];
    assert_eq!(ws.reattach(&listed), [(id("2.1"), 8)]);
    assert!(matches!(
        content(&ws, "2.1"),
        Some(Content::Live {
            iid: 8,
            failed: true,
            ..
        })
    ));
    assert_eq!(ws.tabs.len(), 2);
}

/// Rule 22: a create whose instance was reattached first does not open a second pane.
#[test]
fn a_create_whose_instance_was_reattached_first_focuses_that_pane() {
    let mut ws = Workspace::default();
    ws.new_tab(app("Terminal"));
    assert_eq!(ws.reattach(&[running(9, "Terminal")]), [(id("2.1"), 9)]);
    assert!(!ws.shown_elsewhere(id("2.1"), 4), "no pane shows 4");
    assert!(ws.shown_elsewhere(id("1.1"), 9));
    assert_eq!(content(&ws, "1.1"), None, "the creating pane went");
    assert_eq!(shown(&ws), [("Terminal".to_owned(), Some(9))]);
    assert_eq!(ws.tab().map(|t| t.focused), Some(id("2.1")));
}
