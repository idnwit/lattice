//! Test fixtures: shell frames produced by a real `DeckModel`.

use std::collections::BTreeMap;

use lattice_deck_model::{
    DeckModel, LinkPath, LinkState, PlacementFrame, ShellFrame, WorkerConfig, WorkerId,
};
use lattice_sync_state::{Node, ObjectNode};
use lattice_view_tree::{Line, Run, TerminalCursor, Tone, ViewNode, ViewTree, Widget, encode_tree};
use lattice_workspace::InstanceId;

/// The project every fixture session belongs to (WSPC-36).
pub(crate) const FIXTURE_PROJECT: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";
/// Instance ids by fixture slot.
pub(crate) const IIDS: [&str; 3] = [
    "0123456789abcdef0123456789abcdef",
    "1123456789abcdef0123456789abcdef",
    "2123456789abcdef0123456789abcdef",
];

pub(crate) fn iid(slot: usize) -> InstanceId {
    InstanceId::new(IIDS[slot]).expect("fixture ids are 32 lowercase hex characters")
}

pub(crate) fn worker() -> WorkerId {
    WorkerId::new("b1").expect("literal id is bounded")
}

pub(crate) fn direct() -> LinkState {
    LinkState::Connected {
        path: LinkPath::Direct,
        rtt_ms: 18,
    }
}

/// A deck model with one worker and one placement per `(slot, phase)`.
pub(crate) struct Fixture {
    pub(crate) model: DeckModel,
}

impl Fixture {
    /// Placements `placement-<slot>` referencing each listed instance; `phase`
    /// `None` leaves the instance out of the directory (absent).
    pub(crate) fn new(instances: &[(usize, Option<&str>)]) -> Self {
        let mut model = DeckModel::default();
        model.upsert_worker(WorkerConfig::new(worker(), "b1", direct()));
        model
            .ingest_workspace(&worker(), &workspace(instances))
            .expect("fixture workspace is schema v1");
        model
            .ingest_directory(&worker(), &directory(instances))
            .expect("fixture directory is schema v1");
        Self { model }
    }

    /// Applies `nodes` as the accepted tree of `slot`.
    pub(crate) fn tree(&mut self, slot: usize, nodes: Vec<ViewNode>) -> &mut Self {
        apply_tree(&mut self.model, slot, nodes);
        self
    }

    /// Applies vocabulary-v1 `nodes` as the accepted tree of `slot`.
    pub(crate) fn v1_tree(&mut self, slot: usize, nodes: Vec<ViewNode>) -> &mut Self {
        apply_v1_tree(&mut self.model, slot, nodes);
        self
    }

    /// Applies a tree declaring the unaccepted vocabulary version 2.
    pub(crate) fn incompatible(&mut self, slot: usize) -> &mut Self {
        let bytes = encode_tree(&ViewTree {
            vocabulary_version: 2,
            nodes: Vec::new(),
        });
        self.model
            .apply_view_tree(&worker(), &iid(slot), &bytes)
            .expect("fixture instance is in the directory");
        self
    }

    /// Sets the worker link.
    pub(crate) fn link(&mut self, link: LinkState) -> &mut Self {
        self.model
            .set_link(&worker(), link)
            .expect("fixture worker exists");
        self
    }

    /// A deck with one active worker whose `/projects` and `/workspace`
    /// replicas are confirmed empty (PS-7).
    pub(crate) fn confirmed_empty() -> Self {
        let mut model = DeckModel::default();
        model.upsert_worker(WorkerConfig::new(worker(), "b1", direct()));
        model
            .ingest_projects(&worker(), &projects_node(&[]))
            .expect("empty projects are schema v1");
        model
            .ingest_workspace(&worker(), &empty_workspace())
            .expect("empty workspace is schema v1");
        Self { model }
    }

    /// Ingests a `/projects` snapshot of `(id, name, folder, created)` records.
    pub(crate) fn projects(&mut self, records: &[(&str, &str, &str, f64)]) -> &mut Self {
        let entries = records
            .iter()
            .map(|(id, name, folder, created)| {
                let record = object(
                    "project",
                    vec![
                        ("name", Node::string(name)),
                        ("folder", Node::string(folder)),
                        ("created", Node::number(*created).expect("fixture ordinal")),
                    ],
                );
                ((*id).to_owned(), record)
            })
            .collect::<BTreeMap<_, _>>();
        self.model
            .ingest_projects(&worker(), &Node::Map(entries))
            .expect("fixture projects are schema v1");
        self
    }

    /// Ingests one schema-v1 `/workspace` snapshot into the fixture worker.
    pub(crate) fn ingest_workspace(&mut self, root: &Node) -> &mut Self {
        self.model
            .ingest_workspace(&worker(), root)
            .expect("fixture workspace is schema v1");
        self
    }

    pub(crate) fn frame(&self) -> ShellFrame {
        self.model.shell_frame()
    }

    /// The `index`-th placement of the first tab.
    pub(crate) fn placement(&self, index: usize) -> PlacementFrame {
        self.frame().workspace().sessions()[0].tabs()[0].placements()[index].clone()
    }
}

/// Applies `nodes` as the accepted tree of `slot` on `model`.
pub(crate) fn apply_tree(model: &mut DeckModel, slot: usize, nodes: Vec<ViewNode>) {
    let bytes = encode_tree(&ViewTree {
        vocabulary_version: 0,
        nodes,
    });
    model
        .apply_view_tree(&worker(), &iid(slot), &bytes)
        .expect("fixture instance is in the directory");
}

/// Applies vocabulary-v1 `nodes` as the accepted tree of `slot` on `model`.
pub(crate) fn apply_v1_tree(model: &mut DeckModel, slot: usize, nodes: Vec<ViewNode>) {
    let bytes = encode_tree(&ViewTree {
        vocabulary_version: 1,
        nodes,
    });
    model
        .apply_view_tree(&worker(), &iid(slot), &bytes)
        .expect("fixture instance is in the directory");
}

/// Golden terminal viewer tree from `dev.lattice.terminal` (`KEY_TERMINAL`).
pub(crate) fn terminal_nodes() -> Vec<ViewNode> {
    let line = |runs: Vec<Run>| Line { runs };
    vec![node(
        "terminal",
        None,
        Widget::Terminal {
            cols: 8,
            rows: 2,
            lines: vec![
                line(vec![
                    Run {
                        text: "hi ".to_owned(),
                        tone: Tone::Term,
                        bg: None,
                        attrs: 0,
                    },
                    Run {
                        text: "ok".to_owned(),
                        tone: Tone::Ansi(2),
                        bg: Some(Tone::Base),
                        attrs: 0b0001,
                    },
                ]),
                line(vec![Run {
                    text: "界".to_owned(),
                    tone: Tone::Rgb {
                        r: 0x11,
                        g: 0x22,
                        b: 0x33,
                    },
                    bg: None,
                    attrs: 0b0100,
                }]),
            ],
            cursor: TerminalCursor {
                row: 0,
                col: 0,
                visible: true,
                shape: lattice_view_tree::CursorShape::Block,
                blink: false,
            },
            font_size: 13,
        },
    )]
}

/// The demo tree with the `field` input enabled or disabled.
pub(crate) fn demo_with_field(enabled: bool) -> Vec<ViewNode> {
    demo_nodes()
        .into_iter()
        .map(|mut node| {
            if let Widget::Input { enabled: on, .. } = &mut node.widget {
                *on = enabled;
            }
            node
        })
        .collect()
}

/// A demo tree with every v0 widget plus worker-panel, tools, and status-bar fragments.
pub(crate) fn demo_nodes() -> Vec<ViewNode> {
    vec![
        node("root", None, Widget::Column { gap: 2, grow: true }),
        node("title", Some("root"), text("Counter", Tone::Default)),
        node("count", Some("root"), text("count 0", Tone::Muted)),
        node(
            "actions",
            Some("root"),
            Widget::Row {
                gap: 2,
                grow: false,
            },
        ),
        node("increment", Some("actions"), button("Increment", true)),
        node("disabled", Some("actions"), button("Disabled", false)),
        node(
            "field",
            Some("root"),
            Widget::Input {
                placeholder: "Submit text".to_owned(),
                enabled: true,
            },
        ),
        node(
            "@ext/workerpanel",
            Some("root"),
            Widget::Column {
                gap: 1,
                grow: false,
            },
        ),
        node(
            "w-title",
            Some("@ext/workerpanel"),
            text("Worker", Tone::Default),
        ),
        node("w-action", Some("@ext/workerpanel"), button("Action", true)),
        node(
            "@ext/tools",
            Some("root"),
            Widget::Column {
                gap: 1,
                grow: false,
            },
        ),
        node("tool-press", Some("@ext/tools"), button("Tool", true)),
        node(
            "@ext/statusbar",
            Some("root"),
            Widget::Row {
                gap: 1,
                grow: false,
            },
        ),
        node(
            "s-count",
            Some("@ext/statusbar"),
            text("count 0", Tone::Muted),
        ),
    ]
}

pub(crate) fn node(key: &str, parent: Option<&str>, widget: Widget) -> ViewNode {
    ViewNode {
        key: key.to_owned(),
        parent: parent.map(str::to_owned),
        widget,
    }
}

fn text(value: &str, tone: Tone) -> Widget {
    Widget::Text {
        text: value.to_owned(),
        tone,
    }
}

fn button(label: &str, enabled: bool) -> Widget {
    Widget::Button {
        label: label.to_owned(),
        enabled,
    }
}

fn object(type_name: &str, fields: Vec<(&str, Node)>) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .into_iter()
            .map(|(name, node)| (name.to_owned(), node))
            .collect(),
    })
}

pub(crate) fn directory(instances: &[(usize, Option<&str>)]) -> Node {
    let records = instances.iter().filter_map(|(slot, phase)| {
        let phase = (*phase)?;
        let points = ["statusbar", "tools", "workerpanel"].map(Node::string);
        let record = object(
            "instance",
            vec![
                ("app", Node::string("demo")),
                ("package", Node::string("demo-package")),
                ("mode", Node::string("worker")),
                ("phase", Node::string(phase)),
                ("params", Node::string("")),
                ("extension_points", Node::List(points.to_vec())),
            ],
        );
        Some((IIDS[*slot].to_owned(), record))
    });
    Node::Map(records.collect::<BTreeMap<_, _>>())
}

/// One schema-v1 `/workspace` root carrying `sessions`.
pub(crate) fn workspace_of(sessions: Vec<Node>) -> Node {
    object("workspace", vec![("sessions", Node::List(sessions))])
}

/// One schema-v1 `session` node with `tabs`.
pub(crate) fn session_of(id: &str, project: &str, title: &str, tabs: Vec<Node>) -> Node {
    object(
        "session",
        vec![
            ("id", Node::string(id)),
            ("project", Node::string(project)),
            ("title", Node::string(title)),
            ("tabs", Node::List(tabs)),
        ],
    )
}

/// One schema-v1 `tab` node with `(placement, iid)` main-surface placements.
pub(crate) fn tab_of(id: &str, title: &str, placements: &[(&str, &str)]) -> Node {
    let placements = placements
        .iter()
        .map(|(placement_id, iid)| {
            object(
                "placement",
                vec![
                    ("id", Node::string(placement_id)),
                    ("instance", Node::string(iid)),
                    ("surface", Node::string("main")),
                ],
            )
        })
        .collect();
    object(
        "tab",
        vec![
            ("id", Node::string(id)),
            ("title", Node::string(title)),
            ("placements", Node::List(placements)),
        ],
    )
}

pub(crate) fn projects_node(records: &[(&str, &str, &str, f64)]) -> Node {
    let entries = records
        .iter()
        .map(|(id, name, folder, created)| {
            let record = object(
                "project",
                vec![
                    ("name", Node::string(name)),
                    ("folder", Node::string(folder)),
                    ("created", Node::number(*created).expect("fixture ordinal")),
                ],
            );
            ((*id).to_owned(), record)
        })
        .collect::<BTreeMap<_, _>>();
    Node::Map(entries)
}

fn empty_workspace() -> Node {
    object("workspace", vec![("sessions", Node::List(Vec::new()))])
}

pub(crate) fn workspace(instances: &[(usize, Option<&str>)]) -> Node {
    let placements = instances
        .iter()
        .map(|(slot, _)| {
            object(
                "placement",
                vec![
                    ("id", Node::string(&format!("placement-{slot}"))),
                    ("instance", Node::string(IIDS[*slot])),
                    ("surface", Node::string("main")),
                ],
            )
        })
        .collect();
    let tab = object(
        "tab",
        vec![
            ("id", Node::string("tab-1")),
            ("title", Node::string("Demo")),
            ("placements", Node::List(placements)),
        ],
    );
    let session = object(
        "session",
        vec![
            ("id", Node::string("session-1")),
            ("project", Node::string(FIXTURE_PROJECT)),
            ("title", Node::string("Session")),
            ("tabs", Node::List(vec![tab])),
        ],
    );
    object("workspace", vec![("sessions", Node::List(vec![session]))])
}
