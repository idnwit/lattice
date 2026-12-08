//! 02-sync.md › Shared UI state, rule 12: a refused action changes nothing.

use super::*;

fn node_cases() -> Vec<(&'static str, Node)> {
    let deep = (0..MAX_LAYOUT_DEPTH).fold(slot(1), |child, _| Node::Stack {
        children: vec![child],
    });
    vec![
        (
            "empty split",
            Node::Split {
                dir: SplitDir::V,
                sizes: vec![],
                children: vec![],
            },
        ),
        (
            "sizes do not match",
            Node::Split {
                dir: SplitDir::V,
                sizes: vec![1],
                children: vec![slot(1), slot(2)],
            },
        ),
        (
            "active past the end",
            Node::Tabs {
                active: 1,
                children: vec![slot(1)],
            },
        ),
        ("empty stack", Node::Stack { children: vec![] }),
        (
            "grid too small",
            Node::Grid {
                cols: 1,
                rows: 1,
                children: vec![slot(1), slot(2)],
            },
        ),
        (
            "zero columns",
            Node::Grid {
                cols: 0,
                rows: 1,
                children: vec![slot(1)],
            },
        ),
        (
            "empty widget",
            Node::Slot {
                app: "terminal".into(),
                widget: String::new(),
                iid: iid(1),
            },
        ),
        ("too deep", deep),
    ]
}

#[test]
fn a_layout_that_breaks_the_model_is_refused() {
    for (name, node) in node_cases() {
        assert_eq!(
            Layout::try_new(node),
            Err(UiError::InvalidLayout),
            "case={name}"
        );
    }
    let deepest = (1..MAX_LAYOUT_DEPTH).fold(slot(1), |child, _| Node::Stack {
        children: vec![child],
    });
    assert!(Layout::try_new(deepest).is_ok(), "the limit itself is fine");
}

const GONE: u64 = 99;

fn name(s: &str) -> String {
    s.into()
}

fn workspace_refusals(f: &Fixture) -> Vec<(Action, UiError)> {
    use Action as A;
    let gone = WorkspaceId::from_raw(GONE);
    let create = |name: &str, folder: &str| A::WorkspaceCreate {
        name: name.into(),
        folder: folder.into(),
    };
    let rename = |workspace, name: &str| A::WorkspaceRename {
        workspace,
        name: name.into(),
    };
    vec![
        (create(" ", "/x"), UiError::InvalidName),
        (create("x", ""), UiError::InvalidFolder),
        (rename(gone, "x"), UiError::WorkspaceNotFound),
        (rename(f.a, ""), UiError::InvalidName),
        (
            A::WorkspaceDelete { workspace: gone },
            UiError::WorkspaceNotFound,
        ),
    ]
}

fn session_refusals(f: &Fixture) -> Vec<(Action, UiError)> {
    use Action as A;
    let (gone_ws, gone) = (WorkspaceId::from_raw(GONE), SessionId::from_raw(GONE));
    let create = |workspace, name: &str| A::SessionCreate {
        workspace,
        name: name.into(),
    };
    let rename = |session, name: &str| A::SessionRename {
        session,
        name: name.into(),
    };
    let to = |session, workspace, index| A::SessionMove {
        session,
        workspace,
        index,
    };
    vec![
        (create(gone_ws, "x"), UiError::WorkspaceNotFound),
        (create(f.a, ""), UiError::InvalidName),
        (rename(gone, "x"), UiError::SessionNotFound),
        (rename(f.s1, "\t"), UiError::InvalidName),
        (A::SessionClose { session: gone }, UiError::SessionNotFound),
        (to(gone, f.a, 0), UiError::SessionNotFound),
        (to(f.s1, gone_ws, 0), UiError::WorkspaceNotFound),
        (to(f.s1, f.a, 2), UiError::BadIndex),
        (to(f.s1, f.b, 1), UiError::BadIndex),
    ]
}

fn tab_refusals(f: &Fixture) -> Vec<(Action, UiError)> {
    use Action as A;
    let (gone_s, gone) = (SessionId::from_raw(GONE), TabId::from_raw(GONE));
    let create = |session, name| A::TabCreate {
        session,
        name,
        layout: layout(1),
    };
    let set = |tab, layout| A::TabSetLayout { tab, layout };
    let to = |tab, session, index| A::TabMove {
        tab,
        session,
        index,
    };
    vec![
        (create(gone_s, name("x")), UiError::SessionNotFound),
        (create(f.s1, name("")), UiError::InvalidName),
        (
            A::TabRename {
                tab: gone,
                name: name("x"),
            },
            UiError::TabNotFound,
        ),
        (
            A::TabRename {
                tab: f.t1,
                name: name(""),
            },
            UiError::InvalidName,
        ),
        (A::TabClose { tab: gone }, UiError::TabNotFound),
        (to(gone, f.s1, 0), UiError::TabNotFound),
        (to(f.t1, gone_s, 0), UiError::SessionNotFound),
        (to(f.t1, f.s1, 2), UiError::BadIndex),
        (to(f.t1, f.s2, 1), UiError::BadIndex),
        (set(gone, layout(1)), UiError::TabNotFound),
        (set(f.t1, layout(4)), UiError::InstanceNotFound(iid(4))),
    ]
}

fn refusals(f: &Fixture) -> Vec<(Action, UiError)> {
    let mut all = workspace_refusals(f);
    all.extend(session_refusals(f));
    all.extend(tab_refusals(f));
    all
}

#[test]
fn a_refused_action_changes_nothing() {
    let f = fixture();
    for (action, want) in refusals(&f) {
        let mut tree = f.tree.clone();
        let name = action.name();
        let got = tree.apply(action, &running(&[1, 2, 3]));
        assert_eq!(got, Err(want), "case={name}");
        assert_eq!(tree, f.tree, "case={name}: tree and version unchanged");
    }
}

#[test]
fn a_refusal_does_not_use_up_an_id() {
    let mut f = fixture();
    let bad = Action::WorkspaceCreate {
        name: String::new(),
        folder: "/x".into(),
    };
    assert!(f.tree.apply(bad, &running(&[])).is_err());
    let t3 = new_tab(&mut f.tree, f.s1, "t3");
    assert_eq!(t3.raw(), f.t2.raw() + 1);
}

#[test]
fn refusal_codes_are_stable() {
    let cases = [
        (UiError::WorkspaceNotFound, "workspace.not_found"),
        (UiError::SessionNotFound, "session.not_found"),
        (UiError::TabNotFound, "tab.not_found"),
        (UiError::InstanceNotFound(iid(1)), "proc.not_found"),
        (UiError::InvalidLayout, "layout.invalid"),
        (UiError::InvalidName, "ui.invalid_name"),
        (UiError::InvalidFolder, "ui.invalid_folder"),
        (UiError::BadIndex, "ui.bad_index"),
        (UiError::NotEmpty, "ui.not_empty"),
    ];
    for (err, code) in cases {
        assert_eq!(err.code(), code, "case={err:?}");
    }
}
