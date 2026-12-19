use lattice_view_tree::{Tone, ViewNode, Widget};

use super::*;
use crate::tokens::{SPACE_SCALE, color};

fn node(key: &str, parent: Option<&str>, widget: Widget) -> ViewNode {
    ViewNode {
        key: key.to_owned(),
        parent: parent.map(str::to_owned),
        widget,
    }
}

fn stack_children(desc: &NodeDesc) -> &[NodeDesc] {
    match &desc.kind {
        NodeKind::Stack { children, .. } => children,
        other => panic!("not a stack: {other:?}"),
    }
}

#[test]
fn every_v0_widget_maps_to_its_description() {
    let nodes = vec![
        node("root", None, Widget::Row { gap: 2, grow: true }),
        node(
            "t",
            Some("root"),
            Widget::Text {
                text: "hi".to_owned(),
                tone: Tone::Muted,
            },
        ),
        node(
            "b",
            Some("root"),
            Widget::Button {
                label: "Go".to_owned(),
                enabled: false,
            },
        ),
        node(
            "i",
            Some("root"),
            Widget::Input {
                placeholder: "type".to_owned(),
                enabled: true,
            },
        ),
    ];
    let tree = describe_tree(&nodes);
    assert_eq!(tree.len(), 1);
    let NodeKind::Stack {
        axis, gap, grow, ..
    } = &tree[0].kind
    else {
        panic!("root is a stack")
    };
    assert_eq!(
        (*axis, *gap, *grow),
        (Axis::Horizontal, SPACE_SCALE[1], true)
    );
    let kinds: Vec<_> = stack_children(&tree[0])
        .iter()
        .map(|c| c.kind.clone())
        .collect();
    assert_eq!(
        kinds,
        [
            NodeKind::Text {
                text: "hi".to_owned(),
                hue: color::FG_MUTED
            },
            NodeKind::Button {
                label: "Go".to_owned(),
                enabled: false
            },
            NodeKind::Input {
                placeholder: "type".to_owned(),
                enabled: true
            },
        ]
    );
}

#[test]
fn gap_ordinals_follow_the_ve7_scale() {
    let last = *SPACE_SCALE.last().expect("scale is not empty");
    let cases = [
        (0, 0.0),
        (1, SPACE_SCALE[0]),
        (2, SPACE_SCALE[1]),
        (99, last),
    ];
    for (ordinal, want) in cases {
        assert_eq!(gap_points(ordinal), want, "case={ordinal}");
    }
}

#[test]
fn children_keep_tree_order_and_orphans_become_local_roots() {
    let text = |value: &str| Widget::Text {
        text: value.to_owned(),
        tone: Tone::Default,
    };
    let nodes = vec![
        node(
            "root",
            None,
            Widget::Column {
                gap: 0,
                grow: false,
            },
        ),
        node("b", Some("root"), text("b")),
        node("orphan", Some("projected-away"), text("o")),
        node("a", Some("root"), text("a")),
    ];
    let tree = describe_tree(&nodes);
    let roots: Vec<_> = tree.iter().map(|desc| desc.key.as_str()).collect();
    assert_eq!(roots, ["root", "orphan"]);
    let children: Vec<_> = stack_children(&tree[0])
        .iter()
        .map(|desc| desc.key.as_str())
        .collect();
    assert_eq!(children, ["b", "a"]);
}

#[test]
fn lineage_changes_with_parent_or_variant_but_not_with_properties() {
    let input = |enabled| Widget::Input {
        placeholder: String::new(),
        enabled,
    };
    let lineage = |nodes: &[ViewNode]| stack_children(&describe_tree(nodes)[0])[0].lineage.clone();
    let base = lineage(&[
        node(
            "root",
            None,
            Widget::Column {
                gap: 0,
                grow: false,
            },
        ),
        node("field", Some("root"), input(true)),
    ]);
    let property = lineage(&[
        node("root", None, Widget::Column { gap: 3, grow: true }),
        node("field", Some("root"), input(false)),
    ]);
    let reparented = lineage(&[
        node(
            "other",
            None,
            Widget::Column {
                gap: 0,
                grow: false,
            },
        ),
        node("field", Some("other"), input(true)),
    ]);
    let revariant = lineage(&[
        node(
            "root",
            None,
            Widget::Row {
                gap: 0,
                grow: false,
            },
        ),
        node("field", Some("root"), input(true)),
    ]);
    assert_eq!(base, property);
    assert_ne!(base, reparented);
    assert_ne!(base, revariant);
}

#[test]
fn v1_lines_and_terminal_map_to_descriptions() {
    let run = lattice_view_tree::Run {
        text: "x".to_owned(),
        tone: Tone::Term,
        bg: None,
        attrs: 0,
    };
    let line = || lattice_view_tree::Line {
        runs: vec![run.clone()],
    };
    let lines = node(
        "lines",
        Some("root"),
        Widget::Lines {
            lines: vec![line()],
        },
    );
    let terminal = node(
        "terminal",
        Some("root"),
        Widget::Terminal {
            cols: 2,
            rows: 1,
            lines: vec![line()],
            cursor: lattice_view_tree::TerminalCursor {
                row: 0,
                col: 0,
                visible: true,
                shape: lattice_view_tree::CursorShape::Block,
                blink: false,
            },
            font_size: 12,
        },
    );
    let root = node(
        "root",
        None,
        Widget::Column {
            gap: 0,
            grow: false,
        },
    );
    let tree = describe_tree(&[root, lines, terminal]);
    let children = stack_children(&tree[0]);
    assert_eq!(children.len(), 2);
    match &children[0].kind {
        NodeKind::Lines(desc) => {
            assert_eq!((desc.cols, desc.rows, desc.cells.len()), (1, 1, 1));
            assert_eq!(desc.cells[0].text, "x");
        }
        other => panic!("not lines: {other:?}"),
    }
    match &children[1].kind {
        NodeKind::Terminal(desc) => {
            assert_eq!((desc.cols, desc.rows, desc.font_size), (2, 1, 12));
            assert_eq!(desc.cells.len(), 1);
            assert_eq!(desc.cursor.text.as_deref(), Some("x"));
        }
        other => panic!("not terminal: {other:?}"),
    }
    assert_ne!(children[0].lineage, children[1].lineage);
}

#[test]
fn v1_host_view_stays_unsupported_with_variant_seven() {
    let host = Widget::HostView {
        view: lattice_view_tree::HostView {
            kind: "media".to_owned(),
            payload: Vec::new(),
        },
    };
    assert_eq!(variant(&host), 7);
    let tree = describe_tree(&[node("host", None, host)]);
    assert!(matches!(tree[0].kind, NodeKind::Unsupported));
}

#[test]
fn v1_tree_row_maps_to_tree_row_desc_with_variant_eight() {
    let widget = Widget::TreeRow {
        label: "lib.rs".to_owned(),
        depth: 2,
        kind: lattice_view_tree::TreeRowKind::File,
        selected: true,
        dirty: true,
        enabled: true,
    };
    assert_eq!(variant(&widget), 8);
    let tree = describe_tree(&[node("row", None, widget)]);
    assert_eq!(
        tree[0].kind,
        NodeKind::TreeRow(TreeRowDesc {
            label: "lib.rs".to_owned(),
            depth: 2,
            kind: lattice_view_tree::TreeRowKind::File,
            selected: true,
            dirty: true,
            enabled: true,
        })
    );
}

#[test]
fn v1_tone_roles_resolve_to_design_tokens() {
    let tone = |tone| {
        let nodes = vec![node(
            "root",
            None,
            Widget::Text {
                text: "x".to_owned(),
                tone,
            },
        )];
        match &describe_tree(&nodes)[0].kind {
            NodeKind::Text { hue, .. } => *hue,
            other => panic!("not text: {other:?}"),
        }
    };
    assert_eq!(tone(Tone::Term), color::FG_TERM);
    assert_eq!(tone(Tone::Dim), color::FG_DIM);
    assert_eq!(tone(Tone::Accent), color::ACCENT);
    assert_eq!(tone(Tone::Base), color::BG_0);
    assert_eq!(tone(Tone::Ansi(1)), crate::tokens::ANSI[1]);
    assert_eq!(
        tone(Tone::Rgb { r: 255, g: 0, b: 0 }),
        gpui::Rgba {
            r: 1.0,
            g: 0.0,
            b: 0.0,
            a: 1.0
        }
    );
}
