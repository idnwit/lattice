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
