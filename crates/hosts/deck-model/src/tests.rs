use std::collections::BTreeMap;

use lattice_input_events::{InputEvent, InputEventRecord, decode_event, encode_event};
use lattice_sync_state::{Node, ObjectNode};
use lattice_view_tree::{DiffOp, Tone, ViewNode, ViewTree, Widget, encode_tree};
use lattice_workspace::InstanceId;

use crate::{
    ChromeInput, DeckInputError, DeckModel, DeckModelError, LinkPath, LinkState, PaneStaleness,
    PlacementContent, ShellInput, ShellSurface, ViewTreeApply, ViewerInput, WorkerConfig, WorkerId,
};

const IID: &str = "0123456789abcdef0123456789abcdef";
const IID_FAILED: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
/// The project every fixture session belongs to (WSPC-36).
const FIXTURE_PROJECT: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";

fn object(type_name: &str, fields: &[(&str, Node)]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .iter()
            .map(|(name, node)| ((*name).to_owned(), node.clone()))
            .collect(),
    })
}

fn record(phase: &str, mode: &str, points: &[&str]) -> Node {
    object(
        "instance",
        &[
            ("app", Node::string("demo")),
            ("package", Node::string("pkg")),
            ("mode", Node::string(mode)),
            ("phase", Node::string(phase)),
            ("params", Node::string("")),
            (
                "extension_points",
                Node::List(points.iter().map(|point| Node::string(point)).collect()),
            ),
        ],
    )
}

fn instance_record(phase: &str) -> Node {
    record(phase, "worker", &["statusbar", "tools", "workerpanel"])
}

fn directory() -> Node {
    Node::Map(BTreeMap::from([
        (IID.to_owned(), instance_record("running")),
        (IID_FAILED.to_owned(), instance_record("failed")),
    ]))
}

fn placement(id: &str, instance: &str) -> Node {
    object(
        "placement",
        &[
            ("id", Node::string(id)),
            ("instance", Node::string(instance)),
            ("surface", Node::string("main")),
        ],
    )
}

fn workspace() -> Node {
    object(
        "workspace",
        &[(
            "sessions",
            Node::List(vec![object(
                "session",
                &[
                    ("id", Node::string("s1")),
                    ("project", Node::string(FIXTURE_PROJECT)),
                    ("title", Node::string("Session")),
                    (
                        "tabs",
                        Node::List(vec![object(
                            "tab",
                            &[
                                ("id", Node::string("t1")),
                                ("title", Node::string("Tab")),
                                (
                                    "placements",
                                    Node::List(vec![
                                        placement("p-live", IID),
                                        placement("p-failed", IID_FAILED),
                                        placement("p-missing", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
                                    ]),
                                ),
                            ],
                        )]),
                    ),
                ],
            )]),
        )],
    )
}

fn direct() -> LinkState {
    LinkState::Connected {
        path: LinkPath::Direct,
        rtt_ms: 18,
    }
}

fn relay() -> LinkState {
    LinkState::Connected {
        path: LinkPath::Relay {
            host: "relay.example".to_owned(),
        },
        rtt_ms: 64,
    }
}

fn offline() -> LinkState {
    LinkState::Offline {
        code: "reliable.unreachable",
    }
}

fn worker_id() -> WorkerId {
    WorkerId::new("worker-a").expect("valid worker id")
}

fn instance() -> InstanceId {
    InstanceId::new(IID).expect("valid constant iid")
}

fn model() -> DeckModel {
    let mut model = DeckModel::default();
    let worker = worker_id();
    model.upsert_worker(WorkerConfig::new(worker.clone(), "build-01", direct()));
    model
        .ingest_workspace(&worker, &workspace())
        .expect("workspace fixture is valid");
    model
        .ingest_directory(&worker, &directory())
        .expect("directory fixture is valid");
    model
}

fn node(key: &str, parent: Option<&str>, widget: Widget) -> ViewNode {
    ViewNode {
        key: key.to_owned(),
        parent: parent.map(str::to_owned),
        widget,
    }
}

fn column(gap: u32, grow: bool) -> Widget {
    Widget::Column { gap, grow }
}

fn row(gap: u32, grow: bool) -> Widget {
    Widget::Row { gap, grow }
}

fn text(text: &str, tone: Tone) -> Widget {
    Widget::Text {
        text: text.to_owned(),
        tone,
    }
}

fn button(label: &str, enabled: bool) -> Widget {
    Widget::Button {
        label: label.to_owned(),
        enabled,
    }
}

fn input(placeholder: &str, enabled: bool) -> Widget {
    Widget::Input {
        placeholder: placeholder.to_owned(),
        enabled,
    }
}

fn demo_tree() -> ViewTree {
    ViewTree {
        vocabulary_version: 0,
        nodes: vec![
            node("root", None, column(1, true)),
            node("hero", Some("root"), text("hello", Tone::Default)),
            node("press", Some("root"), button("Press", true)),
            node("disabled", Some("root"), button("Disabled", false)),
            node("field", Some("root"), input("type", true)),
            node("@ext/tools", Some("root"), column(1, false)),
            node("tools-text", Some("@ext/tools"), text("tool", Tone::Muted)),
            node("@ext/workerpanel", Some("root"), column(1, false)),
            node(
                "wp-text",
                Some("@ext/workerpanel"),
                text("worker", Tone::Muted),
            ),
            node("@ext/statusbar", Some("root"), row(1, false)),
            node(
                "status-text",
                Some("@ext/statusbar"),
                text("status", Tone::Muted),
            ),
            node("@ext/unknown", Some("root"), column(1, false)),
            node(
                "unknown-text",
                Some("@ext/unknown"),
                text("nowhere", Tone::Muted),
            ),
        ],
    }
}

fn apply_demo(model: &mut DeckModel) {
    let bytes = encode_tree(&demo_tree());
    let applied = model
        .apply_view_tree(&worker_id(), &instance(), &bytes)
        .expect("worker exists");
    assert!(matches!(applied, ViewTreeApply::Accepted { .. }));
}

#[test]
fn malformed_preserves_the_accepted_baseline_and_shell_content() {
    let mut model = model();
    apply_demo(&mut model);
    let before = model.shell_frame();
    let baseline = model
        .viewer_baseline(&instance())
        .expect("accepted baseline")
        .clone();

    let applied = model
        .apply_view_tree(&worker_id(), &instance(), b"")
        .expect("worker exists");

    assert_eq!(applied, ViewTreeApply::Malformed);
    assert_eq!(model.viewer_baseline(&instance()), Some(&baseline));
    assert_eq!(model.shell_frame(), before);
}

#[test]
fn incompatible_clears_the_baseline_and_the_next_tree_reconciles_from_empty() {
    let mut model = model();
    apply_demo(&mut model);
    let incompatible = [2, 0];
    let applied = model
        .apply_view_tree(&worker_id(), &instance(), &incompatible)
        .expect("worker exists");
    assert_eq!(
        applied,
        ViewTreeApply::Incompatible {
            vocabulary_version: 2
        }
    );
    assert!(model.viewer_baseline(&instance()).is_none());
    assert!(matches!(
        model.shell_frame().workspace().sessions()[0].tabs()[0].placements()[0].content(),
        PlacementContent::Incompatible {
            vocabulary_version: 2
        }
    ));

    let bytes = encode_tree(&demo_tree());
    let reapplied = model
        .apply_view_tree(&worker_id(), &instance(), &bytes)
        .expect("worker exists");
    let ViewTreeApply::Accepted { diff } = reapplied else {
        panic!("tree is accepted after incompatibility")
    };
    assert!(
        diff.ops.iter().all(|op| matches!(
            op,
            DiffOp::CreateNode { .. } | DiffOp::ArrangeChildren { .. }
        )),
        "after a cleared baseline there are no updates or destructions: {diff:?}"
    );
}

#[test]
fn surface_projection_separates_surfaces_and_drops_unknown_extensions() {
    let mut model = model();
    apply_demo(&mut model);
    let keys = |surface| {
        let nodes = model
            .surface_nodes(&instance(), surface)
            .expect("surface exists");
        nodes
            .iter()
            .map(|node| node.key.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        keys(ShellSurface::Main),
        ["root", "hero", "press", "disabled", "field"].map(str::to_owned)
    );
    assert_eq!(
        keys(ShellSurface::Tools),
        ["@ext/tools", "tools-text"].map(str::to_owned)
    );
    assert_eq!(
        keys(ShellSurface::WorkerPanel),
        ["@ext/workerpanel", "wp-text"].map(str::to_owned)
    );
    assert_eq!(
        keys(ShellSurface::StatusBar),
        ["@ext/statusbar", "status-text"].map(str::to_owned)
    );
    for surface in [
        ShellSurface::Main,
        ShellSurface::Tools,
        ShellSurface::WorkerPanel,
        ShellSurface::StatusBar,
        ShellSurface::Tray,
    ] {
        let nodes = model
            .surface_nodes(&instance(), surface)
            .unwrap_or_default();
        assert!(
            !nodes
                .iter()
                .any(|node| node.key.starts_with("@ext/unknown") || node.key == "unknown-text")
        );
    }
}

#[test]
fn shell_frame_projects_fragments_and_placement_absence() {
    let mut model = model();
    apply_demo(&mut model);
    let frame = model.shell_frame();
    assert_eq!(frame.title_bar().worker_title(), "build-01");
    assert_eq!(frame.worker_panel().len(), 1);
    assert_eq!(frame.tools_panel().len(), 1);
    assert_eq!(frame.status_bar().len(), 1);
    assert_eq!(frame.tools_panel()[0].app(), "demo", "case=fragment-app");
    let session = &frame.workspace().sessions()[0];
    assert_eq!((session.id(), session.title()), ("s1", "Session"));
    let placements = frame.workspace().sessions()[0].tabs()[0].placements();
    assert!(matches!(
        placements[0].content(),
        PlacementContent::Ready { .. }
    ));
    assert!(matches!(
        placements[1].content(),
        PlacementContent::FailedInstance { .. }
    ));
    assert_eq!(placements[2].content(), &PlacementContent::AbsentInstance);
}

#[test]
fn disabled_and_wrong_surface_input_produces_no_event() {
    let mut model = model();
    apply_demo(&mut model);
    for (key, want) in [
        ("disabled", DeckInputError::Disabled),
        ("hero", DeckInputError::UnsupportedEvent),
        ("missing", DeckInputError::AbsentTarget),
    ] {
        let got = model.route_input(ShellInput::Viewer(ViewerInput::new(
            instance(),
            ShellSurface::Main,
            key,
            InputEvent::Press,
        )));
        assert_eq!(
            got.err().map(|error| error.code()),
            Some(want.code()),
            "key={key}"
        );
    }
    let wrong_surface = model.route_input(ShellInput::Viewer(ViewerInput::new(
        instance(),
        ShellSurface::Tools,
        "press",
        InputEvent::Press,
    )));
    assert_eq!(
        wrong_surface.err().map(|error| error.code()),
        Some(DeckInputError::AbsentTarget.code())
    );
}

#[test]
fn enabled_press_and_submit_encode_canonical_viewer_events() {
    let mut model = model();
    apply_demo(&mut model);
    for (key, event) in [
        ("press", InputEvent::Press),
        (
            "field",
            InputEvent::Submit {
                text: "hello".to_owned(),
            },
        ),
    ] {
        let routed = model
            .route_input(ShellInput::Viewer(ViewerInput::new(
                instance(),
                ShellSurface::Main,
                key,
                event.clone(),
            )))
            .expect("enabled input routes");
        let crate::InputRoute::Viewer {
            instance: got_iid,
            bytes,
        } = routed
        else {
            panic!("viewer input encoded")
        };
        assert_eq!(got_iid, instance());
        let decoded = decode_event(&bytes).expect("canonical bytes decode");
        assert_eq!(decoded.key, key);
        assert_eq!(decoded.event, event);
    }
}

#[test]
fn chrome_worker_selection_is_device_local() {
    let mut model = model();
    let second = WorkerId::new("worker-b").expect("valid worker id");
    model.upsert_worker(WorkerConfig::new(second.clone(), "laptop", relay()));
    let routed = model.route_input(ShellInput::Chrome(ChromeInput::SelectWorker(second)));
    assert!(matches!(routed, Ok(crate::InputRoute::Chrome(_))));
    let frame = model.shell_frame();
    assert_eq!(frame.title_bar().worker_title(), "laptop");
    assert_eq!(
        frame
            .workers()
            .iter()
            .filter(|worker| worker.active())
            .count(),
        1
    );
}

#[test]
fn select_worker_moves_the_selection_and_preserves_per_worker_state() {
    let mut model = model();
    let first = worker_id();
    let second = WorkerId::new("worker-b").expect("valid worker id");
    model.upsert_worker(WorkerConfig::new(second.clone(), "laptop", relay()));
    assert_eq!(model.active_worker(), Some(&first), "case=first-active");

    model.select_worker(&second).expect("known worker selects");
    assert_eq!(model.active_worker(), Some(&second), "case=selected");
    assert_eq!(model.shell_frame().title_bar().worker_title(), "laptop");

    // Selecting back restores the first worker's intact workspace state:
    // per-worker state is never cleared by a selection change.
    model
        .select_worker(&first)
        .expect("first worker selects back");
    assert_eq!(model.active_worker(), Some(&first), "case=back");
    let frame = model.shell_frame();
    let placements: usize = frame
        .workspace()
        .sessions()
        .iter()
        .flat_map(|session| session.tabs())
        .map(|tab| tab.placements().len())
        .sum();
    assert_eq!(placements, 3, "case=placements-preserved");

    // Chrome routing reaches the same selection.
    let routed = model.route_input(ShellInput::Chrome(ChromeInput::SelectWorker(
        second.clone(),
    )));
    assert!(
        matches!(routed, Ok(crate::InputRoute::Chrome(_))),
        "case=routed"
    );
    assert_eq!(model.active_worker(), Some(&second), "case=routed-active");
}

#[test]
fn select_worker_refuses_unknown_workers() {
    let mut model = model();
    let first = worker_id();
    let unknown = WorkerId::new("worker-z").expect("valid worker id");
    assert_eq!(
        model.select_worker(&unknown),
        Err(DeckModelError::UnknownWorker),
        "case=unknown"
    );
    assert_eq!(model.active_worker(), Some(&first), "case=unchanged");
    let routed = model.route_input(ShellInput::Chrome(ChromeInput::SelectWorker(unknown)));
    assert_eq!(
        routed,
        Err(DeckInputError::UnknownChromeTarget),
        "case=routed-unknown"
    );
}

#[test]
fn model_error_codes_are_stable() {
    for (error, want) in [
        (
            crate::DeckModelError::InvalidWorkspaceSnapshot,
            "deck.invalid_workspace_snapshot",
        ),
        (
            crate::DeckModelError::InvalidDirectorySnapshot,
            "deck.invalid_directory_snapshot",
        ),
        (crate::DeckModelError::UnknownWorker, "deck.unknown_worker"),
        (
            crate::DeckModelError::UnknownInstance,
            "deck.unknown_instance",
        ),
        (
            crate::DeckModelError::ReconcileFailed(lattice_view_tree::ViewTreeError::RootCount),
            "deck.reconcile_failed",
        ),
    ] {
        assert_eq!(error.code(), want);
    }
    for (error, want) in [
        (DeckInputError::LinkUnusable, "deck.input_link_unusable"),
        (
            DeckInputError::InstanceNotLive,
            "deck.input_instance_not_live",
        ),
        (DeckInputError::Busy, "deck.input_busy"),
    ] {
        assert_eq!(error.code(), want);
    }
}

/// Tree with pressable extension content in every declared point.
fn ext_tree() -> ViewTree {
    ViewTree {
        vocabulary_version: 0,
        nodes: vec![
            node("root", None, column(1, true)),
            node("press", Some("root"), button("Press", true)),
            node("@ext/tools", Some("root"), column(1, false)),
            node("tool-btn", Some("@ext/tools"), button("Tool", true)),
            node("@ext/statusbar", Some("root"), row(1, false)),
            node("status-btn", Some("@ext/statusbar"), button("Status", true)),
            node("@ext/tray", Some("root"), column(1, false)),
            node("tray-icon", Some("@ext/tray"), text("icon", Tone::Muted)),
            node("tray-item", Some("@ext/tray"), button("Item", true)),
        ],
    }
}

fn apply_tree(model: &mut DeckModel, iid: &str, tree: &ViewTree) {
    let instance = InstanceId::new(iid).expect("valid constant iid");
    let bytes = encode_tree(tree);
    let applied = model
        .apply_view_tree(&worker_id(), &instance, &bytes)
        .expect("worker exists");
    assert!(matches!(applied, ViewTreeApply::Accepted { .. }));
}

fn press(iid: &str, surface: ShellSurface, key: &str) -> ShellInput {
    ShellInput::Viewer(ViewerInput::new(
        InstanceId::new(iid).expect("valid constant iid"),
        surface,
        key,
        InputEvent::Press,
    ))
}

fn model_with_directory(directory: Node) -> DeckModel {
    let mut model = DeckModel::default();
    let worker = worker_id();
    model.upsert_worker(WorkerConfig::new(worker.clone(), "build-01", direct()));
    model
        .ingest_workspace(&worker, &workspace())
        .expect("workspace fixture is valid");
    model
        .ingest_directory(&worker, &directory)
        .expect("directory fixture is valid");
    model
}

#[test]
fn set_link_updates_only_the_link_and_preserves_all_worker_state() {
    let mut model = model();
    apply_demo(&mut model);
    let routed = model.route_input(ShellInput::Chrome(ChromeInput::FocusPlacement {
        placement_id: "p-live".to_owned(),
    }));
    assert!(routed.is_ok());
    let before = model.shell_frame();
    let baseline = model
        .viewer_baseline(&instance())
        .expect("accepted baseline")
        .clone();

    model
        .set_link(&worker_id(), relay())
        .expect("worker exists");

    let after = model.shell_frame();
    assert_eq!(after.title_bar().link(), Some(&relay()));
    assert_eq!(model.viewer_baseline(&instance()), Some(&baseline));
    // Placements carry the link for their stale treatment (WS-32); every
    // other placement field is unchanged.
    let placements = |frame: &crate::ShellFrame| {
        frame.workspace().sessions()[0].tabs()[0]
            .placements()
            .iter()
            .map(|p| {
                (
                    p.id().to_owned(),
                    p.content().clone(),
                    p.notice().cloned(),
                    p.focused(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(placements(&after), placements(&before));
    assert_eq!(after.tools_panel(), before.tools_panel());
    assert_eq!(after.worker_panel(), before.worker_panel());
    assert_eq!(after.status_bar(), before.status_bar());

    assert_eq!(
        model.set_link(
            &WorkerId::new("missing").expect("valid worker id"),
            direct()
        ),
        Err(crate::DeckModelError::UnknownWorker)
    );
}

#[test]
fn reupserting_a_worker_merges_metadata_without_wiping_state() {
    let mut model = model();
    apply_demo(&mut model);
    let baseline = model
        .viewer_baseline(&instance())
        .expect("accepted baseline")
        .clone();

    model.upsert_worker(WorkerConfig::new(
        worker_id(),
        "renamed",
        LinkState::Connecting,
    ));

    let frame = model.shell_frame();
    assert_eq!(frame.title_bar().worker_title(), "renamed");
    assert_eq!(frame.title_bar().link(), Some(&LinkState::Connecting));
    assert_eq!(model.viewer_baseline(&instance()), Some(&baseline));
    assert!(matches!(
        frame.workspace().sessions()[0].tabs()[0].placements()[0].content(),
        PlacementContent::Ready { .. }
    ));
}

#[test]
fn unusable_link_refuses_viewer_input_and_usable_link_admits_it() {
    let mut model = model();
    apply_demo(&mut model);
    for link in [offline(), LinkState::Asleep, LinkState::Connecting] {
        model
            .set_link(&worker_id(), link.clone())
            .expect("worker exists");
        let got = model.route_input(press(IID, ShellSurface::Main, "press"));
        assert_eq!(got, Err(DeckInputError::LinkUnusable), "link={link:?}");
    }
    // WS-44: a stalled link keeps input flowing.
    let stalled = LinkState::Stalled {
        path: LinkPath::Direct,
    };
    for link in [direct(), relay(), stalled] {
        model
            .set_link(&worker_id(), link.clone())
            .expect("worker exists");
        let got = model.route_input(press(IID, ShellSurface::Main, "press"));
        assert!(
            matches!(got, Ok(crate::InputRoute::Viewer { .. })),
            "link={link:?}"
        );
    }
}

#[test]
fn non_live_or_missing_instance_records_refuse_viewer_input() {
    let mut model = model();
    apply_tree(&mut model, IID_FAILED, &demo_tree());
    assert_eq!(
        model.route_input(press(IID_FAILED, ShellSurface::Main, "press")),
        Err(DeckInputError::InstanceNotLive)
    );

    // No directory record at all: the model cannot prove liveness, so the
    // fail-closed boundary refuses.
    let orphan = "cccccccccccccccccccccccccccccccc";
    assert_eq!(
        model.route_input(press(orphan, ShellSurface::Main, "press")),
        Err(DeckInputError::InstanceNotLive)
    );
}

#[test]
fn focus_ineligible_extension_input_is_absent() {
    let directory = Node::Map(
        [
            (IID.to_owned(), record("running", "pane", &["tools"])),
            (IID_FAILED.to_owned(), record("running", "pane", &["tools"])),
        ]
        .into_iter()
        .collect::<BTreeMap<_, _>>(),
    );
    let mut model = model_with_directory(directory);
    apply_tree(&mut model, IID, &ext_tree());
    apply_tree(&mut model, IID_FAILED, &ext_tree());

    // FU-21: the visible tab's first placement holds instance focus from the
    // start, so its fragment input routes without any click.
    assert!(matches!(
        model.route_input(press(IID, ShellSurface::Tools, "tool-btn")),
        Ok(crate::InputRoute::Viewer { .. })
    ));
    // A pane-mode instance whose placement is not focused is ineligible.
    assert_eq!(
        model.route_input(press(IID_FAILED, ShellSurface::Tools, "tool-btn")),
        Err(DeckInputError::AbsentTarget)
    );

    // Focusing its placement makes the same input routable, and the
    // previously focused fragment leaves the input surface.
    let routed = model.route_input(ShellInput::Chrome(ChromeInput::FocusPlacement {
        placement_id: "p-failed".to_owned(),
    }));
    assert!(routed.is_ok());
    assert!(matches!(
        model.route_input(press(IID_FAILED, ShellSurface::Tools, "tool-btn")),
        Ok(crate::InputRoute::Viewer { .. })
    ));
    assert_eq!(
        model.route_input(press(IID, ShellSurface::Tools, "tool-btn")),
        Err(DeckInputError::AbsentTarget)
    );
}

#[test]
fn undeclared_extension_input_is_absent() {
    let directory = Node::Map(BTreeMap::from([(
        IID.to_owned(),
        record("running", "worker", &["statusbar"]),
    )]));
    let mut model = model_with_directory(directory);
    apply_tree(&mut model, IID, &ext_tree());
    assert_eq!(
        model.route_input(press(IID, ShellSurface::Tools, "tool-btn")),
        Err(DeckInputError::AbsentTarget)
    );
}

fn tray_directory() -> Node {
    Node::Map(BTreeMap::from([(
        IID.to_owned(),
        record("running", "worker", &["tray"]),
    )]))
}

fn tree_with_tray(mut tray_nodes: Vec<ViewNode>) -> ViewTree {
    let mut nodes = vec![
        node("root", None, column(1, true)),
        node("press", Some("root"), button("Press", true)),
    ];
    nodes.append(&mut tray_nodes);
    ViewTree {
        vocabulary_version: 0,
        nodes,
    }
}

#[test]
fn valid_tray_fragment_routes_menu_input() {
    let mut model = model_with_directory(tray_directory());
    apply_tree(&mut model, IID, &ext_tree());
    assert!(matches!(
        model.route_input(press(IID, ShellSurface::Tray, "tray-item")),
        Ok(crate::InputRoute::Viewer { .. })
    ));
}

#[test]
fn tray_shape_violations_render_nothing_and_refuse_input() {
    let cases: Vec<(&str, Vec<ViewNode>)> = vec![
        (
            "root is not a column",
            vec![
                node("@ext/tray", Some("root"), row(1, false)),
                node("tray-icon", Some("@ext/tray"), text("icon", Tone::Muted)),
                node("tray-item", Some("@ext/tray"), button("Item", true)),
            ],
        ),
        (
            "first child is not the text icon",
            vec![
                node("@ext/tray", Some("root"), column(1, false)),
                node("tray-item", Some("@ext/tray"), button("Item", true)),
                node("tray-icon", Some("@ext/tray"), text("icon", Tone::Muted)),
            ],
        ),
        (
            "a menu entry is not a button",
            vec![
                node("@ext/tray", Some("root"), column(1, false)),
                node("tray-icon", Some("@ext/tray"), text("icon", Tone::Muted)),
                node(
                    "tray-item",
                    Some("@ext/tray"),
                    text("not a button", Tone::Muted),
                ),
            ],
        ),
        (
            "a nested submenu column exists below the root",
            vec![
                node("@ext/tray", Some("root"), column(1, false)),
                node("tray-icon", Some("@ext/tray"), text("icon", Tone::Muted)),
                node("tray-item", Some("@ext/tray"), button("Item", true)),
                node("tray-sub", Some("@ext/tray"), column(1, false)),
                node("tray-nested", Some("tray-sub"), button("Nested", true)),
            ],
        ),
    ];
    for (case, tray_nodes) in cases {
        let mut model = model_with_directory(tray_directory());
        apply_tree(&mut model, IID, &tree_with_tray(tray_nodes));
        assert_eq!(
            model.route_input(press(IID, ShellSurface::Tray, "tray-item")),
            Err(DeckInputError::AbsentTarget),
            "case: {case}"
        );
    }
}

#[test]
fn shape_invalid_extension_fragments_render_nothing() {
    // A Column below the statusbar root violates the statusbar shape.
    // An Input inside the tools fragment violates EX-13 everywhere.
    let tree = ViewTree {
        vocabulary_version: 0,
        nodes: vec![
            node("root", None, column(1, true)),
            node("press", Some("root"), button("Press", true)),
            node("@ext/tools", Some("root"), column(1, false)),
            node("tool-field", Some("@ext/tools"), input("type", true)),
            node("@ext/statusbar", Some("root"), row(1, false)),
            node("status-col", Some("@ext/statusbar"), column(1, false)),
            node(
                "status-text",
                Some("status-col"),
                text("status", Tone::Muted),
            ),
        ],
    };
    let mut model = model();
    apply_tree(&mut model, IID, &tree);
    let frame = model.shell_frame();
    assert!(frame.tools_panel().is_empty());
    assert!(frame.status_bar().is_empty());
    assert_eq!(
        model.route_input(press(IID, ShellSurface::Tools, "tool-field")),
        Err(DeckInputError::AbsentTarget)
    );
}

#[test]
fn view_trees_for_instances_outside_the_directory_are_refused_and_not_tracked() {
    let mut model = model();
    let orphan = InstanceId::new("cccccccccccccccccccccccccccccccc").expect("valid iid");
    let bytes = encode_tree(&demo_tree());
    assert_eq!(
        model.apply_view_tree(&worker_id(), &orphan, &bytes),
        Err(crate::DeckModelError::UnknownInstance)
    );
    assert!(model.viewer_baseline(&orphan).is_none());
    assert_eq!(model.tracked_viewers(), 0);
}

#[test]
fn directory_replacement_discards_baselines_of_departed_instances() {
    let mut model = model();
    apply_demo(&mut model);
    assert_eq!(model.tracked_viewers(), 1);
    let only_failed = Node::Map(BTreeMap::from([(
        IID_FAILED.to_owned(),
        instance_record("failed"),
    )]));
    model
        .ingest_directory(&worker_id(), &only_failed)
        .expect("directory fixture is valid");
    assert_eq!(model.tracked_viewers(), 0);
    assert!(model.viewer_baseline(&instance()).is_none());
}

fn submit(iid: &str, text: &str) -> ShellInput {
    ShellInput::Viewer(ViewerInput::new(
        InstanceId::new(iid).expect("valid constant iid"),
        ShellSurface::Main,
        "input",
        InputEvent::Submit {
            text: text.to_owned(),
        },
    ))
}

fn placement_notice(model: &DeckModel) -> Option<crate::InputNotice> {
    model.shell_frame().workspace().sessions()[0].tabs()[0].placements()[0]
        .notice()
        .cloned()
}

#[test]
fn refused_input_leaves_a_notice_until_dismissed() {
    let mut model = model();
    apply_demo(&mut model);
    model
        .set_link(&worker_id(), offline())
        .expect("worker exists");
    assert_eq!(
        model.route_input(submit(IID, "")),
        Err(DeckInputError::LinkUnusable)
    );
    let notice = placement_notice(&model).expect("refusal is visible");
    assert_eq!(notice.kind(), crate::NoticeKind::LinkLost);
    assert_eq!(notice.count(), 1);
    assert_eq!(notice.labels(), ["(empty line)"]);

    // The notice survives a reconnect (FB-13).
    model
        .set_link(&worker_id(), direct())
        .expect("worker exists");
    assert!(placement_notice(&model).is_some());

    model
        .route_input(ShellInput::Chrome(ChromeInput::DismissNotice {
            instance: instance(),
        }))
        .expect("dismiss is chrome behavior");
    assert!(placement_notice(&model).is_none());
}

#[test]
fn notice_keeps_the_last_three_labels_and_flags_overflow() {
    let mut model = model();
    apply_demo(&mut model);
    // An absent node key is refused with a stable code, not a link loss.
    for key in ["a", "b", "c", "d"] {
        let got = model.route_input(press(IID, ShellSurface::Main, key));
        assert_eq!(got, Err(DeckInputError::AbsentTarget));
    }
    let notice = placement_notice(&model).expect("refusal is visible");
    assert_eq!(
        notice.kind(),
        crate::NoticeKind::Refused {
            code: "deck.input_absent_target"
        }
    );
    assert_eq!(notice.count(), 4);
    assert_eq!(notice.labels(), ["b", "c", "d"]);
    assert!(notice.more());
}

#[test]
fn viewer_input_routes_against_the_named_worker_not_the_active_one() {
    let mut model = model();
    apply_demo(&mut model);
    let second = WorkerId::new("worker-b").expect("valid worker id");
    model.upsert_worker(WorkerConfig::new(second.clone(), "build-02", direct()));
    model
        .ingest_workspace(&second, &workspace())
        .expect("workspace fixture is valid");
    model
        .ingest_directory(&second, &directory())
        .expect("directory fixture is valid");
    model.select_worker(&second).expect("known worker selects");

    // An input naming its worker routes there through `route_input` too.
    let named = ViewerInput::new(instance(), ShellSurface::Main, "press", InputEvent::Press)
        .on_worker(worker_id());
    let routed = model.route_input(ShellInput::Viewer(named));
    assert!(
        matches!(routed, Ok(crate::InputRoute::Viewer { .. })),
        "case=named-route {routed:?}"
    );

    // Active worker-b has no accepted tree, but worker-a's viewer routes
    // against worker-a's state while worker-b stays active.
    let routed = model
        .route_input_for(&worker_id(), press(IID, ShellSurface::Main, "press"))
        .expect("worker-a viewer input routes");
    assert!(
        matches!(routed, crate::InputRoute::Viewer { .. }),
        "case=scoped-route"
    );

    model
        .set_link(&worker_id(), offline())
        .expect("worker exists");
    let refused = model.route_input_for(&worker_id(), press(IID, ShellSurface::Main, "press"));
    assert_eq!(
        refused,
        Err(DeckInputError::LinkUnusable),
        "case=scoped-refusal"
    );
    // FB-13: the refusal notice lands on worker-a, not the active worker-b.
    model
        .select_worker(&worker_id())
        .expect("worker-a selects back");
    assert_eq!(
        placement_notice(&model).map(|notice| notice.kind()),
        Some(crate::NoticeKind::LinkLost),
        "case=notice-on-worker-a"
    );
    model.select_worker(&second).expect("worker-b selects");
    assert!(
        placement_notice(&model).is_none(),
        "case=no-notice-on-worker-b"
    );
}

#[test]
fn accepted_input_and_unknown_instances_leave_no_notice() {
    let mut model = model();
    apply_demo(&mut model);
    assert!(
        model
            .route_input(press(IID, ShellSurface::Main, "press"))
            .is_ok()
    );
    assert!(placement_notice(&model).is_none());
    let orphan = "cccccccccccccccccccccccccccccccc";
    assert!(
        model
            .route_input(press(orphan, ShellSurface::Main, "press"))
            .is_err()
    );
    assert_eq!(model.tracked_notices(), 0);
}

fn placements(model: &DeckModel) -> Vec<crate::PlacementFrame> {
    model.shell_frame().workspace().sessions()[0].tabs()[0]
        .placements()
        .to_vec()
}

fn focus(model: &mut DeckModel, placement_id: &str) {
    model
        .route_input(ShellInput::Chrome(ChromeInput::FocusPlacement {
            placement_id: placement_id.to_owned(),
        }))
        .expect("placement exists");
}

#[test]
fn failed_placement_keeps_its_last_accepted_content() {
    let mut model = model();
    apply_tree(&mut model, IID_FAILED, &demo_tree());
    let PlacementContent::FailedInstance {
        app,
        nodes,
        incompatible,
    } = placements(&model)[1].content().clone()
    else {
        panic!("failed record maps to FailedInstance");
    };
    assert_eq!(app, "demo");
    assert_eq!(incompatible, None);
    let want = model
        .surface_nodes(
            &InstanceId::new(IID_FAILED).expect("valid iid"),
            ShellSurface::Main,
        )
        .expect("accepted main surface");
    assert_eq!(nodes, want, "WS-35: content stays visible");
}

#[test]
fn failed_placement_after_an_incompatible_tree_keeps_only_the_placeholder() {
    let mut model = model();
    apply_tree(&mut model, IID_FAILED, &demo_tree());
    let iid = InstanceId::new(IID_FAILED).expect("valid iid");
    model
        .apply_view_tree(&worker_id(), &iid, &[2, 0])
        .expect("instance is in the directory");
    assert_eq!(
        placements(&model)[1].content(),
        &PlacementContent::FailedInstance {
            app: "demo".to_owned(),
            nodes: Vec::new(),
            incompatible: Some(2),
        }
    );
}

#[test]
fn incompatible_tree_replaces_ready_content_with_the_placeholder() {
    let mut model = model();
    apply_demo(&mut model);
    model
        .apply_view_tree(&worker_id(), &instance(), &[2, 0])
        .expect("instance is in the directory");
    assert_eq!(
        placements(&model)[0].content(),
        &PlacementContent::Incompatible {
            vocabulary_version: 2
        },
        "VE-18 and VE-20: no stale Ready content"
    );
}

#[test]
fn exactly_the_focused_placement_carries_the_focus_flag() {
    let mut model = model();
    // FU-21: the visible tab's first placement carries the flag from the start.
    let focused: Vec<_> = placements(&model)
        .iter()
        .filter(|p| p.focused())
        .map(|p| p.id().to_owned())
        .collect();
    assert_eq!(focused, ["p-live"]);
    focus(&mut model, "p-failed");
    let focused: Vec<_> = placements(&model)
        .iter()
        .filter(|p| p.focused())
        .map(|p| p.id().to_owned())
        .collect();
    assert_eq!(focused, ["p-failed"]);
    focus(&mut model, "p-live");
    let focused: Vec<_> = placements(&model)
        .iter()
        .filter(|p| p.focused())
        .map(|p| p.id().to_owned())
        .collect();
    assert_eq!(focused, ["p-live"]);
}

#[test]
fn stale_links_keep_pane_content_and_focus_with_a_stale_treatment() {
    let mut model = model();
    apply_demo(&mut model);
    focus(&mut model, "p-live");
    let live = placements(&model);
    assert_eq!(live[0].staleness(), PaneStaleness::Live);
    let cases = [
        (
            LinkState::Stalled {
                path: LinkPath::Direct,
            },
            PaneStaleness::Stalled,
        ),
        (offline(), PaneStaleness::Offline),
        (LinkState::Connecting, PaneStaleness::Offline),
        (LinkState::Asleep, PaneStaleness::Offline),
    ];
    for (link, want) in cases {
        model
            .set_link(&worker_id(), link.clone())
            .expect("worker exists");
        let stale = placements(&model);
        for (before, after) in live.iter().zip(&stale) {
            assert_eq!(after.staleness(), want, "case={link:?}");
            assert_eq!(after.link(), &link, "case={link:?}");
            assert_eq!(after.content(), before.content(), "case={link:?}");
            assert_eq!(after.focused(), before.focused(), "case={link:?}");
        }
    }
}

#[test]
fn title_bar_carries_the_feedback_status_copy() {
    let mut model = model();
    assert_eq!(
        model.shell_frame().title_bar().status_copy().as_deref(),
        Some("build-01 · direct · 18ms")
    );
    model
        .set_link(&worker_id(), offline())
        .expect("worker exists");
    let frame = model.shell_frame();
    assert_eq!(
        frame.title_bar().link().map(LinkState::label),
        Some("offline")
    );
    assert_eq!(
        frame.title_bar().status_copy().as_deref(),
        Some("build-01 · reconnecting · reliable.unreachable")
    );
    let empty = DeckModel::default().shell_frame();
    assert_eq!(empty.title_bar().link(), None);
    assert_eq!(empty.title_bar().status_copy(), None);
}

#[test]
fn host_refusal_joins_the_refused_notice_with_its_code() {
    let mut model = model();
    apply_demo(&mut model);
    model
        .record_refusal(&worker_id(), &instance(), "intent.app_error", "increment")
        .expect("known instance");
    model
        .record_refusal(&worker_id(), &instance(), "intent.reset", "set_note")
        .expect("known instance");
    let notice = placement_notice(&model).expect("refusal is visible");
    assert_eq!(
        notice.kind(),
        crate::NoticeKind::Refused {
            code: "intent.reset"
        }
    );
    assert_eq!(notice.count(), 2);
    assert_eq!(notice.labels(), ["increment", "set_note"]);
    // FB-26: the shown content is untouched.
    assert!(matches!(
        placement_content(&model),
        PlacementContent::Ready { .. }
    ));
    let orphan = InstanceId::new("cccccccccccccccccccccccccccccccc").expect("valid id");
    assert_eq!(
        model.record_refusal(&worker_id(), &orphan, "intent.reset", "x"),
        Err(DeckModelError::UnknownInstance)
    );
}

#[test]
fn unavailable_viewer_shows_the_unavailable_placeholder() {
    let mut model = model();
    model
        .set_viewer_unavailable(&worker_id(), &instance(), true)
        .expect("known instance");
    assert!(
        matches!(placement_content(&model), PlacementContent::Unavailable { app } if app == "demo"),
        "case=unavailable"
    );
    model
        .set_viewer_unavailable(&worker_id(), &instance(), false)
        .expect("known instance");
    assert_eq!(
        placement_content(&model),
        PlacementContent::Empty,
        "case=cleared"
    );
}

#[test]
fn incompatible_tree_clears_the_unavailable_viewer_flag() {
    let mut model = model();
    model
        .set_viewer_unavailable(&worker_id(), &instance(), true)
        .expect("known instance");
    model
        .apply_view_tree(&worker_id(), &instance(), &[2, 0])
        .expect("worker exists");
    assert_eq!(
        placement_content(&model),
        PlacementContent::Incompatible {
            vocabulary_version: 2
        },
        "case=recovered-viewer-incompatible"
    );
}

fn placement_content(model: &DeckModel) -> PlacementContent {
    model.shell_frame().workspace().sessions()[0].tabs()[0].placements()[0]
        .content()
        .clone()
}

fn terminal_tree() -> ViewTree {
    let line = lattice_view_tree::Line {
        runs: vec![lattice_view_tree::Run {
            text: "x".to_owned(),
            tone: Tone::Term,
            bg: None,
            attrs: 0,
        }],
    };
    let cursor = lattice_view_tree::TerminalCursor {
        row: 0,
        col: 0,
        visible: true,
        shape: lattice_view_tree::CursorShape::Block,
        blink: false,
    };
    ViewTree {
        vocabulary_version: 1,
        nodes: vec![
            node("root", None, column(0, false)),
            node(
                "term",
                Some("root"),
                Widget::Terminal {
                    cols: 2,
                    rows: 1,
                    lines: vec![line.clone()],
                    cursor: cursor.clone(),
                    font_size: 12,
                },
            ),
            node("lines", Some("root"), Widget::Lines { lines: vec![line] }),
            node(
                "host",
                Some("root"),
                Widget::HostView {
                    view: lattice_view_tree::HostView {
                        kind: "media".to_owned(),
                        payload: Vec::new(),
                    },
                },
            ),
        ],
    }
}

fn v1_terminal_model() -> DeckModel {
    let mut model = model();
    let bytes = encode_tree(&terminal_tree());
    let applied = model
        .apply_view_tree(&worker_id(), &instance(), &bytes)
        .expect("worker exists");
    assert!(matches!(applied, ViewTreeApply::Accepted { .. }));
    assert!(matches!(
        placement_content(&model),
        PlacementContent::Ready { .. }
    ));
    model
}

fn v1_terminal_inputs() -> [InputEvent; 4] {
    [
        InputEvent::Key {
            name: lattice_input_events::KeyName::F1,
            shift: false,
            ctrl: true,
            alt: false,
            meta: false,
        },
        InputEvent::Paste {
            text: "hi".to_owned(),
        },
        InputEvent::Mouse {
            action: lattice_input_events::MouseAction::Press,
            button: lattice_input_events::MouseButton::Left,
            col: 0,
            row: 0,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
        },
        InputEvent::Resize { cols: 2, rows: 1 },
    ]
}

#[test]
fn v1_tree_is_accepted_and_terminal_targets_v1_inputs() {
    let mut model = v1_terminal_model();
    for event in v1_terminal_inputs() {
        let routed = model
            .route_input(ShellInput::Viewer(ViewerInput::new(
                instance(),
                ShellSurface::Main,
                "term",
                event,
            )))
            .expect("terminal accepts v1 event");
        assert!(matches!(routed, crate::InputRoute::Viewer { .. }));
    }
}

#[test]
fn terminal_viewer_shape_routes_canonical_v1_event_bytes() {
    let mut model = model();
    let mut tree = terminal_tree();
    if let Some(node) = tree.nodes.iter_mut().find(|node| node.key == "term") {
        node.key = "terminal".to_owned();
    }
    let bytes = encode_tree(&tree);
    assert!(matches!(
        model
            .apply_view_tree(&worker_id(), &instance(), &bytes)
            .expect("worker exists"),
        ViewTreeApply::Accepted { .. }
    ));
    for event in v1_terminal_inputs() {
        let routed = model
            .route_input(ShellInput::Viewer(ViewerInput::new(
                instance(),
                ShellSurface::Main,
                "terminal",
                event.clone(),
            )))
            .expect("terminal viewer accepts v1 events");
        let crate::InputRoute::Viewer {
            instance: got_iid,
            bytes,
        } = routed
        else {
            panic!("viewer input encoded");
        };
        assert_eq!(got_iid, instance());
        let decoded = decode_event(&bytes).expect("canonical bytes decode");
        assert_eq!(
            decoded,
            InputEventRecord {
                key: "terminal".to_owned(),
                event: event.clone()
            }
        );
        assert_eq!(bytes, encode_event(&decoded));
    }
}

#[test]
fn v1_non_terminal_widgets_refuse_input_events() {
    let mut model = v1_terminal_model();
    for event in [
        InputEvent::Press,
        InputEvent::Submit {
            text: "x".to_owned(),
        },
    ] {
        assert_eq!(
            model
                .route_input(ShellInput::Viewer(ViewerInput::new(
                    instance(),
                    ShellSurface::Main,
                    "term",
                    event,
                )))
                .err()
                .map(|error| error.code()),
            Some(DeckInputError::UnsupportedEvent.code())
        );
    }
    for key in ["lines", "host"] {
        assert_eq!(
            model
                .route_input(ShellInput::Viewer(ViewerInput::new(
                    instance(),
                    ShellSurface::Main,
                    key,
                    InputEvent::Resize { cols: 2, rows: 1 },
                )))
                .err()
                .map(|error| error.code()),
            Some(DeckInputError::UnsupportedEvent.code()),
            "key={key}"
        );
    }
}

#[test]
fn notice_labels_use_v1_chord_paste_mouse_and_resize_tokens() {
    let mut model = model();
    apply_demo(&mut model);
    let events = [
        (
            InputEvent::Key {
                name: lattice_input_events::KeyName::Character("A".to_owned()),
                shift: true,
                ctrl: true,
                alt: true,
                meta: true,
            },
            "ctrl+alt+shift+meta+a",
        ),
        (
            InputEvent::Paste {
                text: "hi".to_owned(),
            },
            "paste",
        ),
        (
            InputEvent::Mouse {
                action: lattice_input_events::MouseAction::Motion,
                button: lattice_input_events::MouseButton::None,
                col: 1,
                row: 2,
                shift: false,
                ctrl: false,
                alt: false,
                meta: false,
            },
            "mouse",
        ),
        (InputEvent::Resize { cols: 80, rows: 24 }, "resize"),
    ];
    for (event, want) in events {
        assert!(
            model
                .route_input(ShellInput::Viewer(ViewerInput::new(
                    instance(),
                    ShellSurface::Main,
                    "hero",
                    event,
                )))
                .is_err()
        );
        let notice = placement_notice(&model).expect("refusal notice");
        let labels = notice.labels();
        assert_eq!(labels.last().map(String::as_str), Some(want));
    }
}

#[test]
fn extension_fragments_forbid_terminal_and_host_views() {
    let root = node("@ext/tools", None, column(0, false));
    let terminal = node(
        "term",
        Some("@ext/tools"),
        Widget::Terminal {
            cols: 1,
            rows: 1,
            lines: vec![lattice_view_tree::Line { runs: Vec::new() }],
            cursor: lattice_view_tree::TerminalCursor {
                row: 0,
                col: 0,
                visible: true,
                shape: lattice_view_tree::CursorShape::Default,
                blink: false,
            },
            font_size: 12,
        },
    );
    let host = node(
        "host",
        Some("@ext/tools"),
        Widget::HostView {
            view: lattice_view_tree::HostView {
                kind: "media".to_owned(),
                payload: Vec::new(),
            },
        },
    );
    assert!(
        crate::surface::valid_fragment(vec![root.clone(), terminal], ShellSurface::Tools).is_none()
    );
    assert!(crate::surface::valid_fragment(vec![root, host], ShellSurface::Tools).is_none());
}

#[test]
fn tree_row_allowed_in_tools_and_workerpanel_only_and_accepts_press() {
    let root = node(
        "@ext/tools",
        None,
        Widget::Column {
            gap: 0,
            grow: false,
        },
    );
    let enabled = Widget::TreeRow {
        label: "src".to_owned(),
        depth: 0,
        kind: lattice_view_tree::TreeRowKind::Dir { expanded: true },
        selected: true,
        dirty: false,
        enabled: true,
    };
    let disabled = Widget::TreeRow {
        label: "locked".to_owned(),
        depth: 1,
        kind: lattice_view_tree::TreeRowKind::File,
        selected: false,
        dirty: true,
        enabled: false,
    };
    let frag = vec![root, node("r1", Some("@ext/tools"), enabled.clone())];
    assert!(crate::surface::valid_fragment(frag.clone(), ShellSurface::Tools).is_some());
    assert!(crate::surface::valid_fragment(frag.clone(), ShellSurface::WorkerPanel).is_some());
    assert!(crate::surface::valid_fragment(frag.clone(), ShellSurface::StatusBar).is_none());
    assert!(crate::surface::valid_fragment(frag, ShellSurface::Tray).is_none());
    assert_eq!(
        crate::surface::validate_widget_event(&enabled, &InputEvent::Press),
        Ok(())
    );
    assert_eq!(
        crate::surface::validate_widget_event(&disabled, &InputEvent::Press),
        Err(DeckInputError::Disabled)
    );
    let submit = InputEvent::Submit {
        text: "x".to_owned(),
    };
    assert_eq!(
        crate::surface::validate_widget_event(&enabled, &submit),
        Err(DeckInputError::UnsupportedEvent)
    );
}

#[test]
fn malformed_tree_blocks_demo_input_until_next_accepted_tree() {
    let mut model = model();
    apply_demo(&mut model);
    assert!(
        model
            .route_input(press(IID, ShellSurface::Main, "press"))
            .is_ok()
    );
    let applied = model
        .apply_view_tree(&worker_id(), &instance(), b"")
        .expect("worker exists");
    assert_eq!(applied, ViewTreeApply::Malformed);
    assert!(model.viewer_baseline(&instance()).is_some());
    assert_eq!(
        model.route_input(press(IID, ShellSurface::Main, "press")),
        Err(DeckInputError::NoAcceptedTree)
    );
    apply_demo(&mut model);
    assert!(
        model
            .route_input(press(IID, ShellSurface::Main, "press"))
            .is_ok()
    );
}

fn route_terminal(
    model: &mut DeckModel,
    event: InputEvent,
) -> Result<crate::InputRoute, DeckInputError> {
    model.route_input(ShellInput::Viewer(ViewerInput::new(
        instance(),
        ShellSurface::Main,
        "term",
        event,
    )))
}

#[test]
fn malformed_tree_blocks_terminal_input_until_accepted() {
    let mut model = v1_terminal_model();
    for event in v1_terminal_inputs() {
        assert!(route_terminal(&mut model, event).is_ok());
    }
    assert_eq!(
        model
            .apply_view_tree(&worker_id(), &instance(), b"")
            .expect("worker exists"),
        ViewTreeApply::Malformed
    );
    for event in v1_terminal_inputs() {
        assert_eq!(
            route_terminal(&mut model, event).err(),
            Some(DeckInputError::NoAcceptedTree)
        );
    }
    let bytes = encode_tree(&terminal_tree());
    assert!(matches!(
        model
            .apply_view_tree(&worker_id(), &instance(), &bytes)
            .expect("worker exists"),
        ViewTreeApply::Accepted { .. }
    ));
    assert!(route_terminal(&mut model, InputEvent::Resize { cols: 2, rows: 1 }).is_ok());
}

#[test]
fn incompatible_tree_blocks_terminal_input_until_accepted() {
    let mut model = v1_terminal_model();
    assert_eq!(
        model
            .apply_view_tree(&worker_id(), &instance(), &[2, 0])
            .expect("worker exists"),
        ViewTreeApply::Incompatible {
            vocabulary_version: 2
        }
    );
    for event in v1_terminal_inputs() {
        assert_eq!(
            route_terminal(&mut model, event).err(),
            Some(DeckInputError::NoAcceptedTree)
        );
    }
    let bytes = encode_tree(&terminal_tree());
    assert!(matches!(
        model
            .apply_view_tree(&worker_id(), &instance(), &bytes)
            .expect("worker exists"),
        ViewTreeApply::Accepted { .. }
    ));
    assert!(route_terminal(&mut model, InputEvent::Resize { cols: 2, rows: 1 }).is_ok());
}

fn class_token_cases() -> Vec<(InputEvent, &'static str)> {
    vec![
        (InputEvent::Press, "press"),
        (
            InputEvent::Submit {
                text: "x".to_owned(),
            },
            "submit",
        ),
        (
            InputEvent::Key {
                name: lattice_input_events::KeyName::Enter,
                shift: false,
                ctrl: false,
                alt: false,
                meta: false,
            },
            "key",
        ),
        (
            InputEvent::Paste {
                text: "x".to_owned(),
            },
            "paste",
        ),
        (
            InputEvent::Mouse {
                action: lattice_input_events::MouseAction::Press,
                button: lattice_input_events::MouseButton::Left,
                col: 0,
                row: 0,
                shift: false,
                ctrl: false,
                alt: false,
                meta: false,
            },
            "mouse",
        ),
        (InputEvent::Resize { cols: 80, rows: 24 }, "resize"),
    ]
}

fn refuse_hero(model: &mut DeckModel, event: InputEvent) {
    assert!(
        model
            .route_input(ShellInput::Viewer(ViewerInput::new(
                instance(),
                ShellSurface::Main,
                "hero",
                event,
            )))
            .is_err()
    );
}

#[test]
fn notice_records_input_class_tokens_for_every_event_class() {
    let mut model = model();
    apply_demo(&mut model);
    for (event, class) in class_token_cases() {
        refuse_hero(&mut model, event);
        let notice = placement_notice(&model).expect("refusal notice");
        assert_eq!(notice.class_tokens().last(), Some(&Some(class)));
    }
    let notice = placement_notice(&model).expect("notice exists");
    assert_eq!(
        notice.class_tokens(),
        [Some("paste"), Some("mouse"), Some("resize")]
    );
    model
        .record_refusal(&worker_id(), &instance(), "intent.app_error", "increment")
        .expect("known instance");
    let notice = placement_notice(&model).expect("notice exists");
    assert_eq!(notice.class_tokens(), [Some("mouse"), Some("resize"), None]);
}

#[test]
fn record_input_refusal_keeps_the_class_token() {
    let mut model = model();
    apply_demo(&mut model);
    model
        .record_input_refusal(
            &worker_id(),
            &instance(),
            "deck.input_invalid_event",
            "ctrl+c",
            "key",
        )
        .expect("known instance");
    let notice = placement_notice(&model).expect("refusal is visible");
    assert_eq!(notice.labels(), ["ctrl+c"]);
    assert_eq!(notice.class_tokens(), [Some("key")]);
}

#[test]
fn terminal_view_targets_terminal_inputs_and_the_indicator_press() {
    let widget = Widget::TerminalView {
        cols: 2,
        rows: 1,
        lines: vec![lattice_view_tree::Line { runs: Vec::new() }],
        cursor: lattice_view_tree::TerminalCursor {
            row: 0,
            col: 0,
            visible: false,
            shape: lattice_view_tree::CursorShape::Block,
            blink: false,
        },
        font_size: 12,
        scrolled_rows: 1,
        new_rows: 0,
        selection: None,
    };
    // IE-66: `multi_press` reaches a `terminal_view` node only.
    let multi = InputEvent::MultiPress {
        count: 2,
        col: 0,
        row: 0,
    };
    assert_eq!(
        crate::surface::validate_widget_event(&widget, &multi),
        Ok(())
    );
    assert!(
        crate::surface::validate_widget_event(
            &Widget::Terminal {
                cols: 1,
                rows: 1,
                lines: vec![lattice_view_tree::Line { runs: Vec::new() }],
                cursor: lattice_view_tree::TerminalCursor {
                    row: 0,
                    col: 0,
                    visible: false,
                    shape: lattice_view_tree::CursorShape::Block,
                    blink: false,
                },
                font_size: 12,
            },
            &multi
        )
        .is_err()
    );
    for event in v1_terminal_inputs().into_iter().chain([InputEvent::Press]) {
        assert_eq!(
            crate::surface::validate_widget_event(&widget, &event),
            Ok(())
        );
    }
    let fragment = vec![
        node("@ext/tools", None, column(0, false)),
        node("t", Some("@ext/tools"), widget),
    ];
    assert!(crate::surface::valid_fragment(fragment, ShellSurface::Tools).is_none());
}
