//! 02-sync.md › Shared UI state, rules 6, 7 and 12; specs/features/workspaces-sessions.md, rules 32, 33, 37.

use super::*;

fn iid(raw: u64) -> InstanceId {
    InstanceId::from_raw(raw)
}

fn running(raws: &[u64]) -> BTreeSet<InstanceId> {
    raws.iter().copied().map(iid).collect()
}

fn slot(raw: u64) -> Node {
    Node::Slot {
        app: "terminal".into(),
        widget: "term".into(),
        iid: iid(raw),
    }
}

fn layout(raw: u64) -> Layout {
    Layout::try_new(slot(raw)).unwrap()
}

/// Applies `action` with instances 1–3 running.
fn ok(tree: &mut UiTree, action: Action) -> Option<Created> {
    tree.apply(action, &running(&[1, 2, 3])).unwrap()
}

fn new_ws(tree: &mut UiTree, name: &str) -> WorkspaceId {
    let action = Action::WorkspaceCreate {
        name: name.into(),
        folder: format!("/src/{name}"),
    };
    match ok(tree, action) {
        Some(Created::Workspace(id)) => id,
        other => panic!("created={other:?}"),
    }
}

fn new_session(tree: &mut UiTree, workspace: WorkspaceId, name: &str) -> SessionId {
    let name = name.into();
    match ok(tree, Action::SessionCreate { workspace, name }) {
        Some(Created::Session(id)) => id,
        other => panic!("created={other:?}"),
    }
}

fn new_tab(tree: &mut UiTree, session: SessionId, name: &str) -> TabId {
    let (name, layout) = (name.into(), layout(1));
    match ok(
        tree,
        Action::TabCreate {
            session,
            name,
            layout,
        },
    ) {
        Some(Created::Tab(id)) => id,
        other => panic!("created={other:?}"),
    }
}

fn session_names(tree: &UiTree, w: usize) -> Vec<&str> {
    tree.workspaces()[w]
        .sessions()
        .iter()
        .map(Session::name)
        .collect()
}

fn tab_names(tree: &UiTree, w: usize, s: usize) -> Vec<&str> {
    let tabs = tree.workspaces()[w].sessions()[s].tabs();
    tabs.iter().map(Tab::name).collect()
}

/// A tree with workspace `a` (sessions `s1`, `s2`; `s1` holds tabs `t1`, `t2`) and an empty
/// workspace `b`.
struct Fixture {
    tree: UiTree,
    a: WorkspaceId,
    b: WorkspaceId,
    s1: SessionId,
    s2: SessionId,
    t1: TabId,
    t2: TabId,
}

fn fixture() -> Fixture {
    let mut tree = UiTree::default();
    let a = new_ws(&mut tree, "a");
    let b = new_ws(&mut tree, "b");
    let s1 = new_session(&mut tree, a, "s1");
    let s2 = new_session(&mut tree, a, "s2");
    let t1 = new_tab(&mut tree, s1, "t1");
    let t2 = new_tab(&mut tree, s1, "t2");
    Fixture {
        tree,
        a,
        b,
        s1,
        s2,
        t1,
        t2,
    }
}

#[test]
fn an_empty_tree_starts_at_version_zero() {
    let tree = UiTree::default();
    assert_eq!(tree.version(), 0);
    assert!(tree.workspaces().is_empty());
}

#[test]
fn each_applied_action_raises_the_version_by_one() {
    let f = fixture();
    assert_eq!(f.tree.version(), 6, "six creates");
    let cases = [
        Action::WorkspaceRename {
            workspace: f.a,
            name: "x".into(),
        },
        Action::SessionRename {
            session: f.s1,
            name: "x".into(),
        },
        Action::TabRename {
            tab: f.t1,
            name: "x".into(),
        },
        Action::TabSetLayout {
            tab: f.t1,
            layout: layout(2),
        },
        Action::TabMove {
            tab: f.t1,
            session: f.s2,
            index: 0,
        },
        Action::SessionMove {
            session: f.s2,
            workspace: f.b,
            index: 0,
        },
        Action::TabClose { tab: f.t2 },
        Action::SessionClose { session: f.s1 },
        Action::WorkspaceDelete { workspace: f.a },
    ];
    let mut tree = f.tree;
    for action in cases {
        let (name, before) = (action.name(), tree.version());
        ok(&mut tree, action);
        assert_eq!(tree.version(), before + 1, "case={name}");
    }
}

#[test]
fn a_workspace_is_a_folder_and_an_ordered_list_of_sessions() {
    let f = fixture();
    let ws = &f.tree.workspaces()[0];
    assert_eq!((ws.name(), ws.folder()), ("a", "/src/a"));
    assert_eq!(session_names(&f.tree, 0), ["s1", "s2"]);
    assert_eq!(tab_names(&f.tree, 0, 0), ["t1", "t2"]);
    assert_eq!(
        f.tree.workspaces()[0].sessions()[0].tabs()[0].layout(),
        &layout(1)
    );
}

#[test]
fn renames_change_only_the_name() {
    let mut f = fixture();
    for action in [
        Action::WorkspaceRename {
            workspace: f.a,
            name: "A".into(),
        },
        Action::SessionRename {
            session: f.s2,
            name: "S2".into(),
        },
        Action::TabRename {
            tab: f.t2,
            name: "T2".into(),
        },
    ] {
        ok(&mut f.tree, action);
    }
    assert_eq!(f.tree.workspaces()[0].name(), "A");
    assert_eq!(f.tree.workspaces()[0].folder(), "/src/a");
    assert_eq!(session_names(&f.tree, 0), ["s1", "S2"]);
    assert_eq!(tab_names(&f.tree, 0, 0), ["t1", "T2"]);
}

#[test]
fn an_empty_workspace_or_session_is_deleted() {
    let mut f = fixture();
    ok(&mut f.tree, Action::SessionClose { session: f.s2 });
    assert_eq!(session_names(&f.tree, 0), ["s1"]);
    ok(&mut f.tree, Action::WorkspaceDelete { workspace: f.b });
    assert_eq!(f.tree.workspaces().len(), 1);
    assert_eq!(f.tree.workspaces()[0].id(), f.a);
}

/// 02-sync.md › Shared UI state, rule 13.
#[test]
fn deleting_a_non_empty_workspace_or_session_is_refused_with_ui_not_empty() {
    let f = fixture();
    let cases = [
        Action::WorkspaceDelete { workspace: f.a },
        Action::SessionClose { session: f.s1 },
    ];
    for action in cases {
        let mut tree = f.tree.clone();
        let name = action.name();
        let err = tree.apply(action, &running(&[1, 2, 3])).unwrap_err();
        assert_eq!(err, UiError::NotEmpty, "case={name}");
        assert_eq!(err.code(), "ui.not_empty", "case={name}");
        assert_eq!(tree, f.tree, "case={name}: tree and version unchanged");
    }
}

/// 02-sync.md › Shared UI state, rule 13: a tab is a leaf.
#[test]
fn a_tab_closes_without_an_empty_check() {
    let mut f = fixture();
    ok(&mut f.tree, Action::TabClose { tab: f.t1 });
    assert_eq!(tab_names(&f.tree, 0, 0), ["t2"]);
    ok(&mut f.tree, Action::TabClose { tab: f.t2 });
    assert!(tab_names(&f.tree, 0, 0).is_empty());
    ok(&mut f.tree, Action::SessionClose { session: f.s1 });
    assert_eq!(session_names(&f.tree, 0), ["s2"]);
}

#[test]
fn a_move_reorders_within_its_list() {
    let mut f = fixture();
    let to_end = Action::SessionMove {
        session: f.s1,
        workspace: f.a,
        index: 1,
    };
    ok(&mut f.tree, to_end);
    assert_eq!(session_names(&f.tree, 0), ["s2", "s1"]);
    let to_front = Action::TabMove {
        tab: f.t2,
        session: f.s1,
        index: 0,
    };
    ok(&mut f.tree, to_front);
    assert_eq!(tab_names(&f.tree, 0, 1), ["t2", "t1"]);
}

#[test]
fn a_move_carries_it_to_another_parent() {
    let mut f = fixture();
    let tab = Action::TabMove {
        tab: f.t1,
        session: f.s2,
        index: 0,
    };
    ok(&mut f.tree, tab);
    assert_eq!(tab_names(&f.tree, 0, 0), ["t2"]);
    assert_eq!(tab_names(&f.tree, 0, 1), ["t1"]);
    let session = Action::SessionMove {
        session: f.s2,
        workspace: f.b,
        index: 0,
    };
    ok(&mut f.tree, session);
    assert_eq!(session_names(&f.tree, 0), ["s1"]);
    assert_eq!(session_names(&f.tree, 1), ["s2"]);
    assert_eq!(tab_names(&f.tree, 1, 0), ["t1"]);
    let moved = &f.tree.workspaces()[1].sessions()[0];
    assert_eq!((moved.id(), moved.tabs()[0].id()), (f.s2, f.t1));
}

#[test]
fn set_layout_replaces_the_tabs_one_layout() {
    let mut f = fixture();
    let split = Layout::try_new(Node::Split {
        dir: SplitDir::H,
        sizes: vec![1, 2],
        children: vec![slot(2), slot(3)],
    })
    .unwrap();
    let set = Action::TabSetLayout {
        tab: f.t2,
        layout: split.clone(),
    };
    ok(&mut f.tree, set);
    assert_eq!(
        f.tree.workspaces()[0].sessions()[0].tabs()[1].layout(),
        &split
    );
    assert_eq!(split.iids(), running(&[2, 3]));
    assert!(matches!(split.root(), Node::Split { children, .. } if children.len() == 2));
}

#[test]
fn a_slot_naming_an_instance_the_worker_does_not_run_is_refused_with_proc_not_found() {
    let f = fixture();
    let cases = [
        Action::TabSetLayout {
            tab: f.t1,
            layout: layout(9),
        },
        Action::TabCreate {
            session: f.s1,
            name: "t".into(),
            layout: layout(9),
        },
    ];
    for action in cases {
        let mut tree = f.tree.clone();
        let name = action.name();
        let err = tree.apply(action, &running(&[1, 2, 3])).unwrap_err();
        assert_eq!(err, UiError::InstanceNotFound(iid(9)), "case={name}");
        assert_eq!(err.code(), "proc.not_found", "case={name}");
        assert_eq!(tree, f.tree, "case={name}");
    }
}

#[test]
fn ids_are_never_reused() {
    let mut f = fixture();
    ok(&mut f.tree, Action::TabClose { tab: f.t2 });
    let t3 = new_tab(&mut f.tree, f.s1, "t3");
    assert!(t3.raw() > f.t2.raw(), "t3={t3:?} t2={:?}", f.t2);
}

#[test]
fn action_names_are_stable() {
    let f = fixture();
    let names: Vec<&str> = [
        Action::WorkspaceDelete { workspace: f.a },
        Action::SessionClose { session: f.s1 },
        Action::TabClose { tab: f.t1 },
    ]
    .iter()
    .map(Action::name)
    .collect();
    assert_eq!(names, ["workspace.delete", "session.close", "tab.close"]);
}

mod refused;
