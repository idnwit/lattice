//! Focus composition: extension ordering, eligibility, render scope, and the
//! viewer attachment table.

use std::collections::BTreeMap;

use lattice_sync_state::{Node, ObjectNode};
use lattice_view_tree::{Tone, ViewNode, ViewTree, Widget, encode_tree};
use lattice_workspace::InstanceId;

use crate::{
    ChromeInput, DeckModel, LinkPath, LinkState, ShellInput, ViewTreeApply, WindowKey,
    WorkerConfig, WorkerId,
};

const PLACED: &str = "11111111111111111111111111111111";
const OTHER: &str = "22222222222222222222222222222222";
const LOW: &str = "00000000000000000000000000000000";
const HIGH: &str = "ffffffffffffffffffffffffffffffff";
const PROJECT_X: &str = "0000000000000000000000000000000a";
const PROJECT_Y: &str = "0000000000000000000000000000000b";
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

fn record(app: &str, mode: &str, project: Option<&str>, phase: &str, points: &[&str]) -> Node {
    let mut fields = vec![
        ("app", Node::string(app)),
        ("package", Node::string("pkg")),
        ("mode", Node::string(mode)),
        ("phase", Node::string(phase)),
        ("params", Node::string("")),
        (
            "extension_points",
            Node::List(points.iter().map(|point| Node::string(point)).collect()),
        ),
    ];
    if let Some(project) = project {
        fields.push(("project", Node::string(project)));
    }
    object("instance", &fields)
}

fn directory(records: Vec<(&str, Node)>) -> Node {
    Node::Map(
        records
            .into_iter()
            .map(|(iid, record)| (iid.to_owned(), record))
            .collect::<BTreeMap<_, _>>(),
    )
}

/// `/workspace` with one placement `p-placed` of `PLACED`.
fn workspace() -> Node {
    let placement = object(
        "placement",
        &[
            ("id", Node::string("p-placed")),
            ("instance", Node::string(PLACED)),
            ("surface", Node::string("main")),
        ],
    );
    let tab = object(
        "tab",
        &[
            ("id", Node::string("t1")),
            ("title", Node::string("Tab")),
            ("placements", Node::List(vec![placement])),
        ],
    );
    let session = object(
        "session",
        &[
            ("id", Node::string("s1")),
            ("project", Node::string(FIXTURE_PROJECT)),
            ("title", Node::string("Session")),
            ("tabs", Node::List(vec![tab])),
        ],
    );
    object("workspace", &[("sessions", Node::List(vec![session]))])
}

fn worker() -> WorkerId {
    WorkerId::new("worker-a").expect("valid worker id")
}

fn iid(value: &str) -> InstanceId {
    InstanceId::new(value).expect("valid constant iid")
}

fn model(records: Vec<(&str, Node)>) -> DeckModel {
    let mut model = DeckModel::default();
    let link = LinkState::Connected {
        path: LinkPath::Direct,
        rtt_ms: 1,
    };
    model.upsert_worker(WorkerConfig::new(worker(), "build-01", link));
    model
        .ingest_workspace(&worker(), &workspace())
        .expect("workspace fixture is valid");
    ingest(&mut model, records);
    model
}

fn ingest(model: &mut DeckModel, records: Vec<(&str, Node)>) {
    model
        .ingest_directory(&worker(), &directory(records))
        .expect("directory fixture is valid");
}

/// A tree with one valid `tools` fragment.
fn apply_tools(model: &mut DeckModel, instance: &str) {
    let node = |key: &str, parent: Option<&str>, widget: Widget| ViewNode {
        key: key.to_owned(),
        parent: parent.map(str::to_owned),
        widget,
    };
    let column = Widget::Column {
        gap: 0,
        grow: false,
    };
    let tree = ViewTree {
        vocabulary_version: 0,
        nodes: vec![
            node("root", None, column.clone()),
            node("@ext/tools", Some("root"), column),
            node(
                "tool",
                Some("@ext/tools"),
                Widget::Text {
                    text: instance.to_owned(),
                    tone: Tone::Default,
                },
            ),
        ],
    };
    let applied = model
        .apply_view_tree(&worker(), &iid(instance), &encode_tree(&tree))
        .expect("known instance");
    assert!(matches!(applied, ViewTreeApply::Accepted { .. }));
}

fn tools_order(model: &DeckModel) -> Vec<String> {
    model
        .shell_frame()
        .tools_panel()
        .iter()
        .map(|fragment| format!("{}/{}", fragment.app(), fragment.instance().as_str()))
        .collect()
}

fn focus_placed(model: &mut DeckModel) {
    model
        .route_input(ShellInput::Chrome(ChromeInput::FocusPlacement {
            placement_id: "p-placed".to_owned(),
        }))
        .expect("known placement");
}

#[test]
fn extension_items_order_by_app_id_then_instance_id() {
    let tools = &["tools"];
    let mut model = model(vec![
        (LOW, record("b.app", "worker", None, "running", tools)),
        (HIGH, record("a.app", "worker", None, "running", tools)),
        (OTHER, record("a.app", "worker", None, "running", tools)),
    ]);
    for instance in [LOW, HIGH, OTHER] {
        apply_tools(&mut model, instance);
    }
    // EX-35, EX-36: one item per instance, app id first, then instance id.
    assert_eq!(
        tools_order(&model),
        [
            format!("a.app/{OTHER}"),
            format!("a.app/{HIGH}"),
            format!("b.app/{LOW}"),
        ]
    );
}

#[test]
fn settings_suppresses_and_restores_the_focus_context() {
    let tools = &["tools"];
    let mut model = model(vec![
        (
            PLACED,
            record("p.app", "pane", Some(FIXTURE_PROJECT), "running", tools),
        ),
        (
            HIGH,
            record("g.app", "project", Some(FIXTURE_PROJECT), "running", tools),
        ),
        (OTHER, record("w.app", "worker", None, "running", tools)),
    ]);
    for instance in [PLACED, HIGH, OTHER] {
        apply_tools(&mut model, instance);
    }
    focus_placed(&mut model);
    let full = [
        format!("g.app/{HIGH}"),
        format!("p.app/{PLACED}"),
        format!("w.app/{OTHER}"),
    ];
    assert_eq!(tools_order(&model), full, "case=focused");

    // FU-3: settings suppresses the focus context; worker fragments remain.
    model
        .route_input(ShellInput::Chrome(ChromeInput::SetSettingsActive {
            active: true,
        }))
        .expect("settings routing is valid");
    assert_eq!(
        tools_order(&model),
        [format!("w.app/{OTHER}")],
        "case=settings-active"
    );
    // The suppressed context is absent from the render environment too.
    let scope = model
        .render_scope(&worker(), &iid(OTHER))
        .expect("known instance");
    assert_eq!(scope.focused_instance(), None, "case=env-instance");
    assert_eq!(scope.focused_project(), None, "case=env-project");

    // FU-4: leaving settings restores the previous composition.
    model
        .route_input(ShellInput::Chrome(ChromeInput::SetSettingsActive {
            active: false,
        }))
        .expect("settings routing is valid");
    assert_eq!(tools_order(&model), full, "case=settings-closed");
}

#[test]
fn project_focus_is_the_selected_session_project() {
    let peer_x = record(
        "x.app",
        "project",
        Some(FIXTURE_PROJECT),
        "running",
        &["tools"],
    );
    let peer_y = record("y.app", "project", Some(PROJECT_Y), "running", &["tools"]);
    let mut model = model(vec![(OTHER, peer_x), (HIGH, peer_y)]);
    apply_tools(&mut model, OTHER);
    apply_tools(&mut model, HIGH);
    // FU-20: the selected session supplies project focus all by itself, so
    // the matching project fragment shows with no instance ever focused,
    // and a fragment of another project never does.
    assert_eq!(tools_order(&model), [format!("x.app/{OTHER}")]);
}

#[test]
fn render_scope_names_the_own_binding_and_the_focus_context() {
    let placed = record("a.app", "project", Some(FIXTURE_PROJECT), "running", &[]);
    let peer = record("b.app", "worker", None, "running", &["tools"]);
    let model = model(vec![(PLACED, placed), (OTHER, peer)]);
    let scope = |model: &DeckModel, at| model.render_scope(&worker(), &iid(at));
    // FU-20/FC-2: one focus context per worker, the same for every instance;
    // the visible tab supplies it before any click (FU-21).
    let other = scope(&model, OTHER).expect("known instance");
    assert_eq!(other.project(), None, "case=unbound");
    assert_eq!(other.focused_instance(), Some(&iid(PLACED)), "case=focus");
    assert_eq!(
        other.focused_project(),
        Some(&iid(FIXTURE_PROJECT)),
        "case=project"
    );
    let own = scope(&model, PLACED).expect("known instance");
    assert_eq!(own.project(), Some(&iid(FIXTURE_PROJECT)), "case=own");
    assert_eq!(scope(&model, LOW), None, "case=unknown-instance");
}

/// WN-22, FU-16: a detached window has a pane focus but gives no context.
#[test]
fn only_the_main_window_produces_focus_context() {
    let placed = record("a.app", "project", Some(FIXTURE_PROJECT), "running", &[]);
    let mut model = model(vec![(PLACED, placed)]);
    let own = WindowKey::Tab {
        worker: worker(),
        id: "t1".to_owned(),
    };
    let open = ChromeInput::OpenInNewWindow(own.clone());
    model
        .route_input(ShellInput::Chrome(open))
        .expect("detaches");
    let before = model.render_scope(&worker(), &iid(PLACED));
    let focus = ChromeInput::FocusPlacement {
        placement_id: "p-placed".to_owned(),
    };
    model.route_chrome_in(&own, focus).expect("focuses");
    let focused = model.focused_placement(&own, &worker(), &iid(PLACED));
    assert_eq!(focused, Some("p-placed"), "case=own focus");
    // The detached window's focus never enters the composition context: the
    // render scope is exactly what the main window produced before.
    assert_eq!(model.render_scope(&worker(), &iid(PLACED)), before);
}

#[test]
fn viewer_attachment_follows_placements_and_the_directory_table() {
    let tools = &["tools"];
    let model = model(vec![
        // A placed instance needs its main-surface viewer in any mode.
        (PLACED, record("a.app", "pane", None, "running", &[])),
        (
            OTHER,
            record("a.app", "project", Some(PROJECT_X), "degraded", tools),
        ),
        (LOW, record("a.app", "pane", None, "running", tools)),
        (HIGH, record("a.app", "worker", None, "running", &[])),
    ]);
    let needs = |at| model.needs_viewer(&worker(), &iid(at));
    assert!(needs(PLACED), "case=placed");
    // ID-14 table: live project and worker instances with declared points.
    assert!(needs(OTHER), "case=project-extension-only");
    assert!(!needs(LOW), "case=pane-extension-only");
    assert!(!needs(HIGH), "case=no-points");
    let stopped = model_with_phase("failed");
    assert!(
        !stopped.needs_viewer(&worker(), &iid(OTHER)),
        "case=not-live"
    );
    assert!(!stopped.needs_viewer(&worker(), &iid(LOW)), "case=absent");
}

fn model_with_phase(phase: &str) -> DeckModel {
    model(vec![(
        OTHER,
        record("a.app", "worker", None, phase, &["tools"]),
    )])
}

#[test]
fn a_detached_viewer_shows_no_fragment() {
    let mut model = model(vec![(
        PLACED,
        record("a.app", "pane", None, "running", &["tools"]),
    )]);
    apply_tools(&mut model, PLACED);
    focus_placed(&mut model);
    assert_eq!(
        tools_order(&model),
        [format!("a.app/{PLACED}")],
        "case=shown"
    );
    model.detach_viewer(&worker(), &iid(PLACED));
    assert!(tools_order(&model).is_empty(), "case=detached");
}
