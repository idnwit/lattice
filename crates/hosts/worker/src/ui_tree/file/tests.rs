//! 02-sync.md › Shared UI state, rules 3 and 11; 04-worker.md, Principle rule 2.

use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::ui_tree::{Layout, Node, SplitDir, WorkspaceId};

/// A fresh, empty `worker/` dir.
fn scratch(name: &str) -> PathBuf {
    let worker = std::env::temp_dir().join(format!("lattice-ui-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&worker));
    std::fs::create_dir_all(&worker).unwrap();
    worker
}

fn running() -> BTreeSet<InstanceId> {
    [1, 2].into_iter().map(InstanceId::from_raw).collect()
}

fn slot(raw: u64) -> Node {
    Node::Slot {
        app: "terminal".into(),
        widget: "term".into(),
        iid: InstanceId::from_raw(raw),
    }
}

/// One node of each kind.
fn every_kind() -> Layout {
    Layout::try_new(Node::Split {
        dir: SplitDir::H,
        sizes: vec![1, 3],
        children: vec![
            Node::Tabs {
                active: 0,
                children: vec![
                    slot(1),
                    Node::Stack {
                        children: vec![slot(2)],
                    },
                ],
            },
            Node::Grid {
                cols: 2,
                rows: 1,
                children: vec![slot(1), slot(2)],
            },
        ],
    })
    .unwrap()
}

/// Workspace `w` with session `s` and one tab of every layout kind.
fn fill(store: &mut UiStore) {
    let mut apply = |action| store.apply(action, &running()).unwrap();
    let ws = Action::WorkspaceCreate {
        name: "w".into(),
        folder: "/src/w".into(),
    };
    let Some(Created::Workspace(workspace)) = apply(ws) else {
        panic!("no workspace")
    };
    let name = "s".into();
    let Some(Created::Session(session)) = apply(Action::SessionCreate { workspace, name }) else {
        panic!("no session")
    };
    let (name, layout) = ("t".into(), every_kind());
    apply(Action::TabCreate {
        session,
        name,
        layout,
    });
}

#[test]
fn a_missing_file_restores_an_empty_tree() {
    let worker = scratch("missing");
    let store = UiStore::open(worker.join(UI_TREE_FILE)).unwrap();
    assert_eq!(store.tree(), &UiTree::default());
    assert!(!store.path().exists(), "opening writes nothing");
}

#[test]
fn a_restart_restores_the_tree_and_its_version() {
    let worker = scratch("restart");
    let path = worker.join(UI_TREE_FILE);
    let mut store = UiStore::open(path.clone()).unwrap();
    fill(&mut store);
    let again = UiStore::open(path).unwrap();
    assert_eq!(again.tree(), store.tree());
    assert_eq!(again.tree().version(), 3);
    let tab = &again.tree().workspaces()[0].sessions()[0].tabs()[0];
    assert_eq!(tab.layout(), &every_kind());
}

#[test]
fn ids_stay_fresh_across_a_restart() {
    let worker = scratch("ids");
    let path = worker.join(UI_TREE_FILE);
    let mut store = UiStore::open(path.clone()).unwrap();
    fill(&mut store);
    let mut again = UiStore::open(path).unwrap();
    let ws = Action::WorkspaceCreate {
        name: "w2".into(),
        folder: "/src/w2".into(),
    };
    let created = again.apply(ws, &running()).unwrap();
    assert_eq!(created, Some(Created::Workspace(WorkspaceId::from_raw(4))));
}

#[test]
fn the_file_is_versioned_toml_with_schema_1() {
    let worker = scratch("schema");
    let mut store = UiStore::open(worker.join(UI_TREE_FILE)).unwrap();
    fill(&mut store);
    let text = std::fs::read_to_string(store.path()).unwrap();
    let table: toml::Table = toml::from_str(&text).unwrap();
    assert_eq!(
        table.get("schema"),
        Some(&toml::Value::Integer(1)),
        "{text}"
    );
    assert_eq!(
        table.get("version"),
        Some(&toml::Value::Integer(3)),
        "{text}"
    );
}

#[test]
fn the_file_is_private_and_no_temporary_file_stays() {
    let worker = scratch("private");
    let mut store = UiStore::open(worker.join(UI_TREE_FILE)).unwrap();
    fill(&mut store);
    let mode = std::fs::metadata(store.path())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let names: Vec<String> = std::fs::read_dir(&worker)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, [UI_TREE_FILE]);
}

#[test]
fn a_refused_action_writes_nothing() {
    let worker = scratch("refused");
    let mut store = UiStore::open(worker.join(UI_TREE_FILE)).unwrap();
    let bad = Action::SessionCreate {
        workspace: WorkspaceId::from_raw(7),
        name: "s".into(),
    };
    let err = store.apply(bad, &running()).unwrap_err();
    assert_eq!(err.code(), "workspace.not_found");
    assert!(!store.path().exists());
    assert_eq!(store.tree(), &UiTree::default());
}

#[test]
fn a_failed_write_keeps_the_tree() {
    let worker = scratch("unwritable");
    let mut store = UiStore::open(worker.join("gone").join(UI_TREE_FILE)).unwrap();
    let ws = Action::WorkspaceCreate {
        name: "w".into(),
        folder: "/src/w".into(),
    };
    let err = store.apply(ws, &running()).unwrap_err();
    assert_eq!(err.code(), "ui.io");
    assert_eq!(store.tree(), &UiTree::default());
}

#[test]
fn a_bad_file_fails_the_load_with_its_code() {
    let worker = scratch("bad");
    let path = worker.join(UI_TREE_FILE);
    let dup = "schema = 1\nversion = 2\nnext_id = 3\n\
        [[workspace]]\nid = 1\nname = \"a\"\nfolder = \"/a\"\n\
        [[workspace]]\nid = 1\nname = \"b\"\nfolder = \"/b\"\n";
    let unallocated = "schema = 1\nversion = 1\nnext_id = 1\n\
        [[workspace]]\nid = 1\nname = \"a\"\nfolder = \"/a\"\n";
    let bad_layout = "schema = 1\nversion = 1\nnext_id = 4\n\
        [[workspace]]\nid = 1\nname = \"a\"\nfolder = \"/a\"\n\
        [[workspace.session]]\nid = 2\nname = \"s\"\n\
        [[workspace.session.tab]]\nid = 3\nname = \"t\"\n\
        [workspace.session.tab.layout]\nkind = \"stack\"\nchildren = []\n";
    let cases = [
        ("not toml", "schema = = 1", "ui.parse"),
        ("no schema", "version = 1\nnext_id = 1\n", "ui.parse"),
        ("schema 2", "schema = 2\nversion = 1\n", "ui.schema"),
        (
            "unknown key",
            "schema = 1\nversion = 0\nnext_id = 1\nx = 1\n",
            "ui.parse",
        ),
        ("duplicate id", dup, "ui.invalid"),
        ("unallocated id", unallocated, "ui.invalid"),
        ("invalid layout", bad_layout, "ui.parse"),
    ];
    for (name, text, code) in cases {
        std::fs::write(&path, text).unwrap();
        let err = UiStore::open(path.clone()).unwrap_err();
        assert_eq!(err.code(), code, "case={name}");
    }
}

#[test]
fn an_empty_tree_roundtrips() {
    let tree = UiTree::default();
    let text = tree.to_toml().unwrap();
    assert_eq!(UiTree::from_toml(&text).unwrap(), tree, "{text}");
}
