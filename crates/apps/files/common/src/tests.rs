use std::collections::BTreeMap;

use lattice_input_events::{InputEvent, InputEventRecord, encode_event};
use lattice_sync_state::{
    DomainNode, Node, ObjectNode, encode_node, validate_tree as validate_state,
};
use lattice_view_tree::{
    MAX_NODE_KEY_BYTES, MAX_TREE_DEPTH, MAX_TREE_NODES, MAX_WIDGET_PROP_BYTES, TreeDecode,
    TreeRowKind, Widget, decode_tree, partition_surfaces, validate_tree,
};

use crate::{
    FILES_MAX_EXPANDED_DIRS, FILES_MAX_VISIBLE_ROWS, FILES_TREE_DOMAIN, FILES_TREE_VERSION,
    FILES_TYPE_NAME, FilesError, FsDirListing, FsEntry, FsEntryKind, FsPort, FsPortError,
    KEY_EMPTY, KEY_ERROR, KEY_REFRESH, KEY_TOOLS, METHOD_COLLAPSE, METHOD_EXPAND, METHOD_REFRESH,
    METHOD_SELECT, RunnerLogic, ViewerLogic, decode_files_state, encode_files_state,
    files_registry, row_key,
};

struct FakeFs {
    dirs: BTreeMap<String, Result<FsDirListing, FsPortError>>,
}

impl FakeFs {
    fn with_entries(entries: Vec<(&str, Result<FsDirListing, FsPortError>)>) -> Self {
        let mut dirs = BTreeMap::new();
        for (path, result) in entries {
            dirs.insert(path.to_owned(), result);
        }
        Self { dirs }
    }
}

impl FsPort for FakeFs {
    fn read_dir(&self, path: &str) -> Result<FsDirListing, FsPortError> {
        self.dirs
            .get(path)
            .cloned()
            .unwrap_or(Err(FsPortError::NotFound))
    }
}

fn entry(name: &str, kind: FsEntryKind) -> FsEntry {
    FsEntry {
        name: name.to_owned(),
        kind,
        size: 12,
        mtime: 100,
        etag: None,
    }
}

fn listing(entries: Vec<FsEntry>) -> Result<FsDirListing, FsPortError> {
    Ok(FsDirListing {
        entries,
        truncated: false,
    })
}

#[test]
fn init_loads_root_sorted_dirs_first_and_rejects_nonempty_params() {
    let fs = FakeFs::with_entries(vec![(
        "",
        listing(vec![
            entry("zeta.txt", FsEntryKind::File),
            entry("src", FsEntryKind::Dir),
            entry("alpha.txt", FsEntryKind::File),
            entry("docs", FsEntryKind::Dir),
        ]),
    )]);
    let mut runner = RunnerLogic::new();
    assert_eq!(runner.init(b"x", &fs), Err(FilesError::NonEmptyInitParams));
    runner.init(&[], &fs).expect("empty params succeed");
    let root = runner.state().dirs().get("").expect("root cached");
    let names: Vec<&str> = root.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["docs", "src", "alpha.txt", "zeta.txt"]);
}

#[test]
fn expand_select_collapse_prunes_descendants_and_refresh_updates() {
    let fs = FakeFs::with_entries(vec![
        (
            "",
            listing(vec![
                entry("src", FsEntryKind::Dir),
                entry("README.md", FsEntryKind::File),
            ]),
        ),
        (
            "src",
            listing(vec![
                entry("sub", FsEntryKind::Dir),
                entry("lib.rs", FsEntryKind::File),
            ]),
        ),
        ("src/sub", listing(vec![entry("mod.rs", FsEntryKind::File)])),
    ]);
    let mut runner = RunnerLogic::new();
    runner.init(&[], &fs).expect("init");
    runner
        .intent(METHOD_EXPAND, b"src", &fs)
        .expect("expand src");
    runner
        .intent(METHOD_EXPAND, b"src/sub", &fs)
        .expect("expand src/sub");
    runner
        .intent(METHOD_SELECT, b"src/sub/mod.rs", &fs)
        .expect("select");
    assert_eq!(runner.state().expanded(), ["src", "src/sub"]);
    assert_eq!(runner.state().selected(), Some("src/sub/mod.rs"));

    runner
        .intent(METHOD_COLLAPSE, b"src", &fs)
        .expect("collapse src");
    assert!(runner.state().expanded().is_empty());
    assert!(!runner.state().dirs().contains_key("src"));
    assert!(!runner.state().dirs().contains_key("src/sub"));

    let updated_fs = FakeFs::with_entries(vec![(
        "",
        listing(vec![entry("CHANGELOG.md", FsEntryKind::File)]),
    )]);
    runner
        .intent(METHOD_REFRESH, &[], &updated_fs)
        .expect("refresh");
    assert_eq!(runner.state().dirs()[""].entries[0].name, "CHANGELOG.md");
}

#[test]
fn invalid_paths_and_unknown_methods_are_rejected_without_mutating_state() {
    let fs = FakeFs::with_entries(vec![("", listing(Vec::new()))]);
    let mut runner = RunnerLogic::new();
    runner.init(&[], &fs).expect("init");
    let before = runner.state().clone();
    for bad in [
        b"".as_slice(),
        b"/abs",
        b"src/",
        b"../escape",
        b"src/../etc",
        b"src//sub",
        b"a\0b",
        &[0xff],
    ] {
        assert!(runner.intent(METHOD_EXPAND, bad, &fs).is_err());
        assert!(runner.intent(METHOD_SELECT, bad, &fs).is_err());
    }
    assert_eq!(
        runner.intent("write", b"x", &fs),
        Err(FilesError::UnknownMethod)
    );
    assert_eq!(
        runner.intent(METHOD_REFRESH, b"extra", &fs),
        Err(FilesError::InvalidPayload)
    );
    assert_eq!(runner.state(), &before);
}

#[test]
fn expanded_limit_and_fs_errors_are_bounded_and_nonfatal() {
    let mut dirs = vec![("", listing(Vec::new()))];
    for idx in 0..=FILES_MAX_EXPANDED_DIRS {
        dirs.push((
            Box::leak(format!("d{idx}").into_boxed_str()),
            listing(Vec::new()),
        ));
    }
    let fs = FakeFs::with_entries(dirs);
    let mut runner = RunnerLogic::new();
    runner.init(&[], &fs).expect("init");
    for idx in 0..FILES_MAX_EXPANDED_DIRS {
        runner
            .intent(METHOD_EXPAND, format!("d{idx}").as_bytes(), &fs)
            .expect("within cap");
    }
    assert_eq!(
        runner.intent(
            METHOD_EXPAND,
            format!("d{FILES_MAX_EXPANDED_DIRS}").as_bytes(),
            &fs
        ),
        Err(FilesError::TooManyExpanded)
    );

    let denied_fs = FakeFs::with_entries(vec![("", Err(FsPortError::Denied))]);
    let mut err_runner = RunnerLogic::new();
    err_runner
        .init(&[], &denied_fs)
        .expect("stores notice instead of failing");
    assert_eq!(err_runner.state().error(), Some("access denied"));
}

#[test]
fn state_round_trips_and_rejects_noncanonical_domain_bytes() {
    let fs = FakeFs::with_entries(vec![(
        "",
        listing(vec![
            entry("src", FsEntryKind::Dir),
            entry("a.txt", FsEntryKind::File),
        ]),
    )]);
    let mut runner = RunnerLogic::new();
    runner.init(&[], &fs).expect("init");
    let encoded = encode_files_state(runner.state());
    let decoded = decode_files_state(&encoded).expect("round-trip");
    assert_eq!(decoded, *runner.state());
    validate_state(&decoded.to_node(), &files_registry()).expect("valid state tree");

    let mut fields = BTreeMap::new();
    fields.insert("error".to_owned(), Node::string(""));
    fields.insert("expanded".to_owned(), Node::List(Vec::new()));
    fields.insert("selected".to_owned(), Node::string(""));
    fields.insert(
        "tree".to_owned(),
        Node::Domain(DomainNode {
            type_name: FILES_TREE_DOMAIN.to_owned(),
            version: FILES_TREE_VERSION,
            payload: vec![0xaa, 0xbb],
        }),
    );
    let malformed = encode_node(&Node::Object(ObjectNode {
        type_name: FILES_TYPE_NAME.to_owned(),
        fields,
    }));
    assert_eq!(
        decode_files_state(&malformed),
        Err(FilesError::InvalidState)
    );
}

#[test]
fn viewer_renders_valid_tools_fragment_and_routes_actions() {
    let fs = FakeFs::with_entries(vec![
        (
            "",
            listing(vec![
                entry("src", FsEntryKind::Dir),
                entry("a.txt", FsEntryKind::File),
            ]),
        ),
        ("src", listing(vec![entry("lib.rs", FsEntryKind::File)])),
    ]);
    let mut runner = RunnerLogic::new();
    runner.init(&[], &fs).expect("init");
    runner
        .intent(METHOD_EXPAND, b"src", &fs)
        .expect("expand src");
    runner
        .intent(METHOD_SELECT, b"src/lib.rs", &fs)
        .expect("select lib.rs");

    let mut viewer = ViewerLogic::new();
    viewer
        .load(&encode_files_state(runner.state()))
        .expect("load");
    let bytes = viewer.render();
    let TreeDecode::Accepted(tree) = decode_tree(&bytes) else {
        panic!("expected accepted view tree");
    };
    validate_tree(&tree).expect("valid tree bounds");
    assert_eq!(tree.vocabulary_version, 1);
    assert_node_bounds(&tree);
    assert_refresh_button(&tree);
    let partition = partition_surfaces(&tree).expect("partition");
    assert!(partition.tools.contains(&KEY_TOOLS.to_owned()));
    assert!(partition.tools.contains(&"files.header.spacer".to_owned()));
    assert!(partition.tools.contains(&KEY_REFRESH.to_owned()));
    assert!(partition.tools.contains(&"files.list".to_owned()));

    let rows: Vec<&Widget> = tree
        .nodes
        .iter()
        .filter(|node| node.key.starts_with("files.row."))
        .map(|node| &node.widget)
        .collect();
    assert_eq!(
        rows,
        [
            &tree_row("src", 0, TreeRowKind::Dir { expanded: true }, false),
            &tree_row("lib.rs", 1, TreeRowKind::File, true),
            &tree_row("a.txt", 0, TreeRowKind::File, false),
        ]
    );

    assert_press(&viewer, &row_key(0), METHOD_COLLAPSE, b"src");
    assert_press(&viewer, &row_key(1), METHOD_SELECT, b"src/lib.rs");
    assert_press(&viewer, KEY_REFRESH, METHOD_REFRESH, &[]);
}

fn assert_node_bounds(tree: &lattice_view_tree::ViewTree) {
    assert!(tree.nodes.len() <= MAX_TREE_NODES);
    for node in &tree.nodes {
        assert!(node.key.len() <= MAX_NODE_KEY_BYTES);
        match &node.widget {
            Widget::Button { label, .. } | Widget::TreeRow { label, .. } => {
                assert!(label.len() <= MAX_WIDGET_PROP_BYTES);
            }
            _ => {}
        }
    }
}

fn assert_refresh_button(tree: &lattice_view_tree::ViewTree) {
    let refresh = tree
        .nodes
        .iter()
        .find(|node| node.key == KEY_REFRESH)
        .expect("refresh node");
    assert_eq!(
        refresh.widget,
        Widget::Button {
            label: "↻".to_owned(),
            enabled: true,
        }
    );
}

fn tree_row(label: &str, depth: u8, kind: TreeRowKind, selected: bool) -> Widget {
    Widget::TreeRow {
        label: label.to_owned(),
        depth,
        kind,
        selected,
        dirty: false,
        enabled: true,
    }
}

fn assert_press(viewer: &ViewerLogic, key: &str, method: &str, payload: &[u8]) {
    let event = encode_event(&InputEventRecord {
        key: key.to_owned(),
        event: InputEvent::Press,
    });
    let actions = viewer.handle(&event).expect("handle");
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].method(), method);
    assert_eq!(actions[0].payload(), payload);
}

#[test]
fn viewer_handles_empty_error_and_respects_node_cap_with_many_entries() {
    let entries: Vec<FsEntry> = (0..(FILES_MAX_VISIBLE_ROWS + 30))
        .map(|i| entry(&format!("f{i:03}.txt"), FsEntryKind::File))
        .collect();
    let fs = FakeFs::with_entries(vec![("", listing(entries))]);
    let mut runner = RunnerLogic::new();
    runner.init(&[], &fs).expect("init");
    let mut viewer = ViewerLogic::new();
    viewer
        .load(&encode_files_state(runner.state()))
        .expect("load");
    let tree = viewer.tree();
    validate_tree(&tree).expect("capped within MAX_TREE_NODES");
    assert!(tree.nodes.len() <= MAX_TREE_NODES);
    const { assert!(MAX_TREE_DEPTH >= 3) };

    let err_fs = FakeFs::with_entries(vec![("", Err(FsPortError::Io))]);
    let mut err_runner = RunnerLogic::new();
    err_runner.init(&[], &err_fs).expect("init");
    viewer
        .load(&encode_files_state(err_runner.state()))
        .expect("load");
    let err_tree = viewer.tree();
    assert!(err_tree.nodes.iter().any(|node| node.key == KEY_ERROR));
    assert!(!err_tree.nodes.iter().any(|node| node.key == KEY_EMPTY));
}

#[test]
fn viewer_parents_list_entries_under_files_list_and_keeps_header_under_tools() {
    let fs = FakeFs::with_entries(vec![(
        "",
        listing(vec![
            entry("a.txt", FsEntryKind::File),
            entry("link", FsEntryKind::Symlink),
        ]),
    )]);
    let mut runner = RunnerLogic::new();
    runner.init(&[], &fs).expect("init");
    runner
        .intent(METHOD_SELECT, b"link", &fs)
        .expect("select link");
    let mut viewer = ViewerLogic::new();
    viewer
        .load(&encode_files_state(runner.state()))
        .expect("load");
    let tree = viewer.tree();
    let parent_of = |key: &str| -> Option<&str> {
        tree.nodes
            .iter()
            .find(|node| node.key == key)
            .and_then(|node| node.parent.as_deref())
    };
    assert_eq!(parent_of("files.header"), Some(KEY_TOOLS));
    assert_eq!(parent_of("files.list"), Some(KEY_TOOLS));
    assert_eq!(parent_of(&row_key(0)), Some("files.list"));
    assert_eq!(parent_of(&row_key(1)), Some("files.list"));

    let rows: Vec<&Widget> = tree
        .nodes
        .iter()
        .filter(|node| node.key.starts_with("files.row."))
        .map(|node| &node.widget)
        .collect();
    assert_eq!(
        rows,
        [
            &tree_row("a.txt", 0, TreeRowKind::File, false),
            &tree_row("link", 0, TreeRowKind::Symlink, true),
        ]
    );
}
