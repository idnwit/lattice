use crate::{
    DiffOp, MAX_NODE_KEY_BYTES, MAX_TEXT_BYTES, MAX_TREE_BYTES, MAX_TREE_DEPTH, MAX_TREE_NODES,
    MAX_WIDGET_PROP_BYTES, Surface, Tone, TreeDecode, ViewNode, ViewTree, ViewTreeError, Widget,
    decode_tree, diff_trees, encode_tree, partition_surfaces, surface_of, validate_tree,
};

fn column() -> Widget {
    Widget::Column {
        gap: 0,
        grow: false,
    }
}

fn row() -> Widget {
    Widget::Row {
        gap: 0,
        grow: false,
    }
}

fn text(text: &str) -> Widget {
    Widget::Text {
        text: text.to_owned(),
        tone: Tone::Default,
    }
}

fn node(key: &str, parent: Option<&str>, widget: Widget) -> ViewNode {
    ViewNode {
        key: key.to_owned(),
        parent: parent.map(str::to_owned),
        widget,
    }
}

fn tree(nodes: Vec<ViewNode>) -> ViewTree {
    ViewTree {
        vocabulary_version: 0,
        nodes,
    }
}

fn root_only(widget: Widget) -> ViewTree {
    tree(vec![node("r", None, widget)])
}

fn malformed(bytes: &[u8], error: ViewTreeError) {
    assert_eq!(decode_tree(bytes), TreeDecode::Malformed(error));
}

#[test]
fn minimal_tree_has_golden_bytes() {
    assert_eq!(
        encode_tree(&root_only(column())),
        [0, 1, 1, 114, 0, 0, 0, 0]
    );
}

#[test]
fn widget_variant_indices_have_golden_bytes() {
    let widgets = [
        (column(), [0, 1, 1, 114, 0, 0, 0, 0]),
        (row(), [0, 1, 1, 114, 0, 1, 0, 0]),
        (text(""), [0, 1, 1, 114, 0, 2, 0, 0]),
        (
            Widget::Button {
                label: String::new(),
                enabled: false,
            },
            [0, 1, 1, 114, 0, 3, 0, 0],
        ),
        (
            Widget::Input {
                placeholder: String::new(),
                enabled: false,
            },
            [0, 1, 1, 114, 0, 4, 0, 0],
        ),
    ];
    for (index, (widget, golden)) in widgets.into_iter().enumerate() {
        assert_eq!(encode_tree(&root_only(widget)), golden, "index={index}");
    }
}

#[test]
fn tone_variant_indices_have_golden_bytes() {
    for (tone, index) in [(Tone::Default, 0), (Tone::Muted, 1)] {
        let bytes = encode_tree(&root_only(Widget::Text {
            text: String::new(),
            tone,
        }));
        assert_eq!(bytes, [0, 1, 1, 114, 0, 2, 0, index]);
    }
}

#[test]
fn canonical_tree_roundtrips() {
    let input = tree(vec![
        node("root", None, column()),
        node("row", Some("root"), row()),
        node("text", Some("row"), text("hello")),
        node(
            "button",
            Some("row"),
            Widget::Button {
                label: "Run".to_owned(),
                enabled: true,
            },
        ),
    ]);
    let bytes = encode_tree(&input);
    assert_eq!(decode_tree(&bytes), TreeDecode::Accepted(input));
}

#[test]
fn malformed_unknown_variant_and_trailing_bytes_reject() {
    malformed(&[], ViewTreeError::Decode);
    malformed(&[0], ViewTreeError::Decode);
    let mut unknown_widget = encode_tree(&root_only(column()));
    unknown_widget[5] = 5;
    malformed(&unknown_widget, ViewTreeError::Decode);
    let mut unknown_tone = encode_tree(&root_only(text("")));
    unknown_tone[7] = 2;
    malformed(&unknown_tone, ViewTreeError::Decode);
    let mut trailing = encode_tree(&root_only(column()));
    trailing.push(0);
    malformed(&trailing, ViewTreeError::Decode);
}

#[test]
fn noncanonical_varints_reject() {
    let mut version = encode_tree(&root_only(column()));
    version.insert(0, 0x80);
    version[1] = 0x00;
    malformed(&version, ViewTreeError::Decode);
    let mut key_len = encode_tree(&root_only(column()));
    key_len[2] = 0x81;
    key_len.insert(3, 0x00);
    malformed(&key_len, ViewTreeError::Decode);
}

#[test]
fn unsupported_version_ignores_remaining_bytes() {
    assert_eq!(
        decode_tree(&[2, 255, 0, 3]),
        TreeDecode::Incompatible {
            vocabulary_version: 2
        }
    );
    let mut encoded = root_only(column());
    encoded.vocabulary_version = 7;
    assert_eq!(
        decode_tree(&encode_tree(&encoded)),
        TreeDecode::Incompatible {
            vocabulary_version: 7
        }
    );
}

#[test]
fn malformed_prefix_is_not_incompatible() {
    malformed(&[0x80], ViewTreeError::Decode);
    malformed(&[0x80, 0x00, 1], ViewTreeError::Decode);
}

#[test]
fn key_shape_and_unique_key_validation() {
    let empty_key = tree(vec![node("", None, column())]);
    assert_eq!(validate_tree(&empty_key), Err(ViewTreeError::EmptyKey));
    let long = "x".repeat(MAX_NODE_KEY_BYTES + 1);
    let long_key = tree(vec![node(&long, None, column())]);
    assert_eq!(
        validate_tree(&long_key),
        Err(ViewTreeError::Bound { what: "key-bytes" })
    );
    let duplicate = tree(vec![
        node("root", None, column()),
        node("root", Some("root"), column()),
    ]);
    assert_eq!(validate_tree(&duplicate), Err(ViewTreeError::DuplicateKey));
}

#[test]
fn exactly_one_root_is_required() {
    assert_eq!(
        validate_tree(&tree(Vec::new())),
        Err(ViewTreeError::RootCount)
    );
    let two_roots = tree(vec![
        node("one", None, column()),
        node("two", None, column()),
    ]);
    assert_eq!(validate_tree(&two_roots), Err(ViewTreeError::RootCount));
}

#[test]
fn parent_order_existence_and_container_validation() {
    let missing = tree(vec![
        node("root", None, column()),
        node("child", Some("missing"), text("x")),
    ]);
    assert_eq!(validate_tree(&missing), Err(ViewTreeError::ParentOrder));
    let self_parent = tree(vec![
        node("root", None, column()),
        node("child", Some("child"), text("x")),
    ]);
    assert_eq!(validate_tree(&self_parent), Err(ViewTreeError::ParentOrder));
    let leaf_parent = tree(vec![
        node("root", None, column()),
        node("leaf", Some("root"), text("x")),
        node("child", Some("leaf"), text("y")),
    ]);
    assert_eq!(
        validate_tree(&leaf_parent),
        Err(ViewTreeError::ParentNotContainer)
    );
}

#[test]
fn depth_and_node_count_bounds_are_enforced() {
    let mut nodes = vec![node("n0", None, column())];
    for depth in 1..=MAX_TREE_DEPTH {
        nodes.push(node(
            &format!("n{depth}"),
            Some(&format!("n{}", depth - 1)),
            column(),
        ));
    }
    assert_eq!(
        validate_tree(&tree(nodes)),
        Err(ViewTreeError::Depth),
        "case=depth"
    );
    let mut wide = vec![node("root", None, column())];
    for index in 0..MAX_TREE_NODES {
        wide.push(node(&format!("c{index}"), Some("root"), text("x")));
    }
    assert_eq!(
        validate_tree(&tree(wide)),
        Err(ViewTreeError::Bound { what: "tree-nodes" })
    );
}

#[test]
fn widget_string_bounds_are_enforced() {
    let long_text = "x".repeat(MAX_TEXT_BYTES + 1);
    let text_tree = tree(vec![
        node("root", None, column()),
        node("text", Some("root"), text(&long_text)),
    ]);
    assert_eq!(
        validate_tree(&text_tree),
        Err(ViewTreeError::Bound { what: "text-bytes" })
    );
    let long_prop = "x".repeat(MAX_WIDGET_PROP_BYTES + 1);
    let button_tree = tree(vec![
        node("root", None, column()),
        node(
            "button",
            Some("root"),
            Widget::Button {
                label: long_prop.clone(),
                enabled: true,
            },
        ),
    ]);
    assert_eq!(
        validate_tree(&button_tree),
        Err(ViewTreeError::Bound {
            what: "widget-prop-bytes"
        })
    );
    let input_tree = tree(vec![
        node("root", None, column()),
        node(
            "input",
            Some("root"),
            Widget::Input {
                placeholder: long_prop,
                enabled: true,
            },
        ),
    ]);
    assert_eq!(
        validate_tree(&input_tree),
        Err(ViewTreeError::Bound {
            what: "widget-prop-bytes"
        })
    );
}

#[test]
fn serialized_tree_byte_bound_is_enforced() {
    let mut nodes = vec![node("root", None, column())];
    for index in 0..MAX_TREE_NODES - 1 {
        let key = format!("t{index:03}{}", "k".repeat(60));
        nodes.push(node(&key, Some("root"), text(&"x".repeat(MAX_TEXT_BYTES))));
    }
    let large = tree(nodes);
    assert!(encode_tree(&large).len() > MAX_TREE_BYTES);
    assert_eq!(
        validate_tree(&large),
        Err(ViewTreeError::Bound { what: "tree-bytes" })
    );
    malformed(
        &encode_tree(&large),
        ViewTreeError::Bound { what: "tree-bytes" },
    );
}

#[test]
fn decode_rejects_validation_failure_as_whole_tree() {
    let invalid = tree(vec![
        node("root", None, column()),
        node("child", Some("missing"), text("x")),
    ]);
    malformed(&encode_tree(&invalid), ViewTreeError::ParentOrder);
}

#[test]
fn empty_diff_has_no_operations() {
    let current = tree(vec![
        node("root", None, column()),
        node("child", Some("root"), text("same")),
    ]);
    let plan = diff_trees(Some(&current), &current).expect("valid trees");
    assert_eq!(plan.ops, Vec::new());
}

#[test]
fn empty_initial_plan_creates_nodes_and_arranges() {
    let current = tree(vec![
        node("root", None, column()),
        node("child", Some("root"), text("new")),
    ]);
    let plan = diff_trees(None, &current).expect("valid tree");
    assert!(matches!(plan.ops[0], DiffOp::CreateNode { .. }));
    assert!(matches!(plan.ops[1], DiffOp::CreateNode { .. }));
    assert!(matches!(
        plan.ops[2],
        DiffOp::ArrangeChildren { ref parent, .. } if parent == "root"
    ));
}

#[test]
fn same_variant_property_change_updates_in_place() {
    let before = tree(vec![
        node("root", None, column()),
        node("child", Some("root"), text("before")),
    ]);
    let after = tree(vec![
        node("root", None, column()),
        node("child", Some("root"), text("after")),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    assert_eq!(plan.ops.len(), 1);
    assert!(matches!(
        plan.ops[0],
        DiffOp::UpdateNode { ref key, .. } if key == "child"
    ));
}

fn nested_before(widget: Widget) -> ViewTree {
    tree(vec![
        node("root", None, column()),
        node("container", Some("root"), widget),
        node("child", Some("container"), text("same")),
    ])
}

#[test]
fn variant_change_recreates_complete_subtree_without_descendant_adoption() {
    let before = nested_before(column());
    let after = nested_before(row());
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    let recreation = plan.ops.iter().find_map(|op| match op {
        DiffOp::RecreateSubtree { key, nodes } => Some((key, nodes)),
        _ => None,
    });
    let (key, nodes) = recreation.expect("variant change recreates");
    assert_eq!(key, "container");
    assert_eq!(
        nodes
            .iter()
            .map(|node| node.key.as_str())
            .collect::<Vec<_>>(),
        ["container", "child"]
    );
    assert!(
        !plan.ops.iter().any(|op| matches!(
            op,
            DiffOp::UpdateNode { key, .. } | DiffOp::CreateNode {
                node: ViewNode { key, .. },
            } if key == "child"
        )),
        "descendant is covered by recreation and never adopted"
    );
}

#[test]
fn parent_change_recreates_instead_of_moving() {
    let before = tree(vec![
        node("root", None, column()),
        node("left", Some("root"), column()),
        node("right", Some("root"), column()),
        node("child", Some("left"), text("same")),
    ]);
    let after = tree(vec![
        node("root", None, column()),
        node("left", Some("root"), column()),
        node("right", Some("root"), column()),
        node("child", Some("right"), text("same")),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    assert!(plan.ops.iter().any(|op| matches!(
        op,
        DiffOp::RecreateSubtree { key, .. } if key == "child"
    )));
    assert!(!plan.ops.iter().any(|op| matches!(
        op,
        DiffOp::UpdateNode { key, .. } if key == "child"
    )));
}

#[test]
fn sibling_reorder_arranges_without_recreation() {
    let before = tree(vec![
        node("root", None, column()),
        node("a", Some("root"), text("a")),
        node("b", Some("root"), text("b")),
    ]);
    let after = tree(vec![
        node("root", None, column()),
        node("b", Some("root"), text("b")),
        node("a", Some("root"), text("a")),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    assert_eq!(
        plan.ops,
        vec![DiffOp::ArrangeChildren {
            parent: "root".to_owned(),
            child_keys: vec!["b".to_owned(), "a".to_owned()],
        }]
    );
}

#[test]
fn destroy_is_outermost_and_covers_descendants() {
    let before = nested_before(column());
    let after = tree(vec![node("root", None, column())]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    assert_eq!(
        plan.ops,
        vec![DiffOp::DestroySubtree {
            key: "container".to_owned()
        }]
    );
}

fn surface_tree() -> ViewTree {
    tree(vec![
        node("root", None, column()),
        node("mainbox", Some("root"), column()),
        node("mainleaf", Some("mainbox"), text("main")),
        node("@ext/tools", Some("root"), column()),
        node("toolleaf", Some("@ext/tools"), text("tool")),
        node("@ext/workerpanel", Some("root"), text("worker")),
        node("@ext/statusbar", Some("root"), text("status")),
        node("@ext/tray", Some("root"), text("tray")),
        node("@ext/mystery", Some("root"), column()),
        node("unknownleaf", Some("@ext/mystery"), text("unknown")),
    ])
}

#[test]
fn surface_membership_is_structural_not_widget_based() {
    let input = surface_tree();
    assert_eq!(
        surface_of(&input, "root"),
        Ok(Some(Surface::Main)),
        "case=root"
    );
    assert_eq!(
        surface_of(&input, "mainleaf"),
        Ok(Some(Surface::Main)),
        "case=main"
    );
    assert_eq!(
        surface_of(&input, "toolleaf"),
        Ok(Some(Surface::Tools)),
        "case=tools"
    );
    assert_eq!(
        surface_of(&input, "@ext/workerpanel"),
        Ok(Some(Surface::WorkerPanel)),
        "case=leaf-extension-root"
    );
    assert_eq!(surface_of(&input, "absent"), Ok(None), "case=absent-key");
}

#[test]
fn partition_assigns_every_node_and_unknown_extensions_are_distinct() {
    let input = surface_tree();
    let partition = partition_surfaces(&input).expect("valid tree");
    assert_eq!(partition.main, ["root", "mainbox", "mainleaf"]);
    assert_eq!(partition.tools, ["@ext/tools", "toolleaf"]);
    assert_eq!(partition.workerpanel, ["@ext/workerpanel"]);
    assert_eq!(partition.statusbar, ["@ext/statusbar"]);
    assert_eq!(partition.tray, ["@ext/tray"]);
    assert_eq!(partition.unknown.len(), 1);
    assert_eq!(partition.unknown[0].key, "@ext/mystery");
    assert_eq!(
        partition.unknown[0].node_keys,
        ["@ext/mystery", "unknownleaf"]
    );
    assert!(
        Surface::UnknownExtension("@ext/mystery".to_owned()).renders_nowhere(),
        "unknown extension renders nowhere"
    );
}

#[test]
fn deep_extension_member_uses_direct_root_child_not_widget_kind() {
    let input = tree(vec![
        node("root", None, column()),
        node("plain", Some("root"), column()),
        node("@ext/tools", Some("root"), column()),
        node("nested", Some("@ext/tools"), column()),
        node("leaf", Some("nested"), text("x")),
        node("not-extension", Some("plain"), text("@ext/tools")),
    ]);
    assert_eq!(surface_of(&input, "leaf"), Ok(Some(Surface::Tools)));
    assert_eq!(surface_of(&input, "not-extension"), Ok(Some(Surface::Main)));
}

#[test]
fn error_codes_are_stable() {
    assert_eq!(ViewTreeError::Decode.code(), "view_tree.decode");
    assert_eq!(ViewTreeError::RootCount.code(), "view_tree.root_count");
}

#[test]
fn moving_into_recreated_subtree_destroys_old_incarnation_before_reuse_of_key() {
    let before = tree(vec![
        node("root", None, column()),
        node("a", Some("root"), column()),
        node("holder", Some("root"), column()),
        node("child", Some("holder"), text("same")),
    ]);
    let after = tree(vec![
        node("root", None, column()),
        node("a", Some("root"), row()),
        node("holder", Some("root"), column()),
        node("child", Some("a"), text("same")),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    assert!(plan.ops.iter().any(|op| matches!(
        op,
        DiffOp::DestroySubtree { key } if key == "child"
    )));
    let recreation = plan.ops.iter().find_map(|op| match op {
        DiffOp::RecreateSubtree { key, nodes } if key == "a" => Some(nodes),
        _ => None,
    });
    assert!(
        recreation
            .expect("outer recreation")
            .iter()
            .any(|node| node.key == "child"),
        "fresh child is part of the outer recreated subtree"
    );
    assert_destructions_precede_creations(&plan.ops);
    assert_no_duplicate_destructions(&plan.ops);
}

fn assert_destructions_precede_creations(ops: &[DiffOp]) {
    let mut creation_seen = false;
    for op in ops {
        match op {
            DiffOp::CreateNode { .. } | DiffOp::RecreateSubtree { .. } => creation_seen = true,
            DiffOp::DestroySubtree { key } => assert!(
                !creation_seen,
                "destruction of {key} must precede every creation"
            ),
            _ => {}
        }
    }
}

fn assert_no_duplicate_destructions(ops: &[DiffOp]) {
    let mut keys = Vec::new();
    for op in ops {
        if let DiffOp::DestroySubtree { key } = op {
            assert!(!keys.contains(key), "duplicate destruction of {key}");
            keys.push(key.clone());
        }
    }
}

#[test]
fn move_into_recreated_subtree_through_absent_chain_destroys_up_front() {
    // The moved key's before chain passes through an absent node whose own
    // destruction is covered by a late recreation. That late destruction
    // must not count as coverage for the reused key.
    let before = tree(vec![
        node("root", None, column()),
        node("outer", Some("root"), column()),
        node("holder", Some("outer"), column()),
        node("moved", Some("holder"), text("same")),
        node("panel", Some("root"), column()),
    ]);
    let after = tree(vec![
        node("root", None, column()),
        node("panel", Some("root"), row()),
        node("moved", Some("panel"), text("same")),
        node("outer", Some("root"), row()),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    // Destructions are outermost: the absent `holder` is the emitted
    // candidate and its up-front destroy covers `moved`.
    let destroy_index = plan
        .ops
        .iter()
        .position(|op| matches!(op, DiffOp::DestroySubtree { key } if key == "holder"))
        .expect("absent holder is destroyed up front, covering moved");
    assert!(
        !plan.ops.iter().any(|op| matches!(
            op,
            DiffOp::DestroySubtree { key } if key == "moved"
        )),
        "moved is covered by its candidate ancestor and emits no overlapping destroy"
    );
    let recreate_index = plan
        .ops
        .iter()
        .position(|op| matches!(op, DiffOp::RecreateSubtree { key, .. } if key == "panel"))
        .expect("outer panel is recreated");
    assert!(
        destroy_index < recreate_index,
        "old incarnation is destroyed before the key is reused"
    );
    assert_destructions_precede_creations(&plan.ops);
    assert_no_duplicate_destructions(&plan.ops);
}

#[test]
fn recreation_root_covered_by_absent_ancestor_is_idempotent() {
    // `gone` is absent in the after tree, so its outermost destruction also
    // removes the old `moved`. `moved` is still a top recreation root in the
    // after tree, and its recreation must tolerate the already-absent root.
    let before = tree(vec![
        node("root", None, column()),
        node("gone", Some("root"), column()),
        node("moved", Some("gone"), text("same")),
    ]);
    let after = tree(vec![
        node("root", None, column()),
        node("moved", Some("root"), text("same")),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    let destroy_index = plan
        .ops
        .iter()
        .position(|op| matches!(op, DiffOp::DestroySubtree { key } if key == "gone"))
        .expect("absent ancestor is destroyed");
    let recreate_index = plan
        .ops
        .iter()
        .position(|op| matches!(op, DiffOp::RecreateSubtree { key, .. } if key == "moved"))
        .expect("moved is recreated as a top recreation root");
    assert!(destroy_index < recreate_index);
    assert_destructions_precede_creations(&plan.ops);
    assert_no_duplicate_destructions(&plan.ops);
    assert_plan_applies_without_duplicate_live_keys(&before, &after, &plan.ops);
}

#[test]
fn move_between_recreated_subtrees_destroys_up_front_without_duplicates() {
    let before = tree(vec![
        node("root", None, column()),
        node("left", Some("root"), column()),
        node("moved", Some("left"), text("same")),
        node("right", Some("root"), column()),
    ]);
    let after = tree(vec![
        node("root", None, column()),
        node("left", Some("root"), row()),
        node("right", Some("root"), row()),
        node("moved", Some("right"), text("same")),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    assert_eq!(
        plan.ops
            .iter()
            .filter(|op| matches!(op, DiffOp::DestroySubtree { key } if key == "moved"))
            .count(),
        1,
        "exactly one up-front destruction covers the moved key"
    );
    assert!(
        !plan.ops.iter().any(|op| matches!(
            op,
            DiffOp::RecreateSubtree { key, .. } if key == "moved"
        )),
        "suppressed recreation never emits its own recreation"
    );
    assert_destructions_precede_creations(&plan.ops);
    assert_no_duplicate_destructions(&plan.ops);
}

#[test]
fn recreation_subtree_is_complete_and_parent_before_child() {
    let before = tree(vec![
        node("root", None, column()),
        node("container", Some("root"), column()),
        node("mid", Some("container"), column()),
        node("leaf", Some("mid"), text("leaf")),
        node("sibling", Some("container"), text("sibling")),
    ]);
    let mut after_nodes = before.nodes.clone();
    after_nodes[1] = node("container", Some("root"), row());
    let after = tree(after_nodes);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    let nodes = plan
        .ops
        .iter()
        .find_map(|op| match op {
            DiffOp::RecreateSubtree { key, nodes } if key == "container" => Some(nodes),
            _ => None,
        })
        .expect("variant change recreates");
    let keys: Vec<&str> = nodes.iter().map(|node| node.key.as_str()).collect();
    assert_eq!(
        keys,
        ["container", "mid", "leaf", "sibling"],
        "recreation carries the complete after subtree"
    );
    let position: std::collections::BTreeMap<&str, usize> =
        keys.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    for node in nodes {
        if let Some(parent) = &node.parent
            && let Some(parent_position) = position.get(parent.as_str())
        {
            assert!(
                parent_position < &position[&node.key.as_str()],
                "parent {parent} precedes child",
            );
        }
    }
    assert!(
        !plan.ops.iter().any(|op| matches!(
            op,
            DiffOp::UpdateNode { key, .. }
                | DiffOp::CreateNode {
                    node: ViewNode { key, .. },
                }
                | DiffOp::RecreateSubtree { key, .. }
            if key == "mid" || key == "leaf" || key == "sibling"
        )),
        "no individual operations inside the recreated subtree"
    );
}

#[test]
fn multibyte_varint_version_prefix_is_decoded() {
    // 128 as a canonical postcard varint is [0x80, 0x01].
    assert_eq!(
        decode_tree(&[0x80, 0x01, 255]),
        TreeDecode::Incompatible {
            vocabulary_version: 128
        }
    );
    // 16384 as a canonical postcard varint is [0x80, 0x80, 0x01].
    assert_eq!(
        decode_tree(&[0x80, 0x80, 0x01, 0, 0]),
        TreeDecode::Incompatible {
            vocabulary_version: 16384
        }
    );
}

#[test]
fn multibyte_length_payloads_roundtrip() {
    let long_key = "k".repeat(64);
    let long_text = "x".repeat(300);
    let input = tree(vec![
        node("root", None, column()),
        node(&long_key, Some("root"), text(&long_text)),
    ]);
    let bytes = encode_tree(&input);
    assert_eq!(decode_tree(&bytes), TreeDecode::Accepted(input));
}

#[test]
fn non_direct_nested_extension_keys_are_main() {
    let input = tree(vec![
        node("root", None, column()),
        node("plain", Some("root"), column()),
        node("@ext/nested", Some("plain"), column()),
        node("leaf", Some("@ext/nested"), text("x")),
    ]);
    assert_eq!(
        surface_of(&input, "@ext/nested"),
        Ok(Some(Surface::Main)),
        "extension prefix only reserves direct root children"
    );
    assert_eq!(surface_of(&input, "leaf"), Ok(Some(Surface::Main)));
    let partition = partition_surfaces(&input).expect("valid tree");
    assert_eq!(partition.main.len(), 4);
    assert!(partition.unknown.is_empty());
}

#[test]
fn root_key_with_extension_prefix_is_not_an_extension_surface() {
    let input = tree(vec![
        node("@ext/tools", None, column()),
        node("child", Some("@ext/tools"), text("x")),
    ]);
    assert_eq!(
        surface_of(&input, "@ext/tools"),
        Ok(Some(Surface::Main)),
        "the root is never a direct root child"
    );
    assert_eq!(surface_of(&input, "child"), Ok(Some(Surface::Main)));
}

fn destroy_in_model(elements: &mut std::collections::BTreeMap<String, Option<String>>, key: &str) {
    let doomed: Vec<String> = elements
        .keys()
        .filter(|candidate| {
            let mut current = (*candidate).clone();
            loop {
                if current == key {
                    return true;
                }
                match elements.get(&current).and_then(|parent| parent.clone()) {
                    Some(parent) => current = parent,
                    None => return false,
                }
            }
        })
        .cloned()
        .collect();
    for dead in doomed {
        elements.remove(&dead);
    }
}

/// Deterministic key-map model of a host element tree. Applying the plan
/// must never reuse a key while its old incarnation is still live, and the
/// final live key set must equal the after tree.
fn assert_plan_applies_without_duplicate_live_keys(
    before: &ViewTree,
    after: &ViewTree,
    ops: &[DiffOp],
) {
    let mut elements: std::collections::BTreeMap<String, Option<String>> = before
        .nodes
        .iter()
        .map(|node| (node.key.clone(), node.parent.clone()))
        .collect();
    for op in ops {
        match op {
            DiffOp::DestroySubtree { key } => destroy_in_model(&mut elements, key),
            DiffOp::CreateNode { node } => {
                assert!(
                    !elements.contains_key(&node.key),
                    "duplicate live key {} created by {op:?}",
                    node.key
                );
                elements.insert(node.key.clone(), node.parent.clone());
            }
            DiffOp::RecreateSubtree { key, nodes } => {
                destroy_in_model(&mut elements, key);
                for node in nodes {
                    assert!(
                        !elements.contains_key(&node.key),
                        "duplicate live key {} recreated by {op:?}",
                        node.key
                    );
                    elements.insert(node.key.clone(), node.parent.clone());
                }
            }
            DiffOp::UpdateNode { key, .. } | DiffOp::ArrangeChildren { parent: key, .. } => {
                assert!(elements.contains_key(key), "live key {key} for {op:?}");
            }
        }
    }
    let live: Vec<&String> = elements.keys().collect();
    let expected: Vec<&String> = after.nodes.iter().map(|node| &node.key).collect();
    let mut live_sorted = live.clone();
    let mut expected_sorted = expected.clone();
    live_sorted.sort();
    expected_sorted.sort();
    assert_eq!(live_sorted, expected_sorted, "final live keys match after");
}

#[test]
fn swap_between_recreated_containers_destroys_both_old_incarnations_up_front() {
    // Review regression: both leaves change parents across two recreated
    // containers. Neither old incarnation is inside its after top root's
    // before subtree, so both need explicit up-front destruction.
    let before = tree(vec![
        node("root", None, column()),
        node("k", Some("root"), column()),
        node("a", Some("k"), text("same")),
        node("c", Some("root"), column()),
        node("b", Some("c"), text("same")),
    ]);
    let after = tree(vec![
        node("root", None, column()),
        node("c", Some("root"), row()),
        node("a", Some("c"), text("same")),
        node("k", Some("root"), row()),
        node("b", Some("k"), text("same")),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    let recreate_index = plan
        .ops
        .iter()
        .position(|op| matches!(op, DiffOp::RecreateSubtree { .. }))
        .expect("containers recreate");
    for leaf in ["a", "b"] {
        let destroy_index = plan
            .ops
            .iter()
            .position(|op| matches!(op, DiffOp::DestroySubtree { key } if key == leaf))
            .expect("{leaf} old incarnation is explicitly destroyed");
        assert!(
            destroy_index < recreate_index,
            "{leaf} destruction precedes every recreation"
        );
    }
    assert_destructions_precede_creations(&plan.ops);
    assert_no_duplicate_destructions(&plan.ops);
    assert_plan_applies_without_duplicate_live_keys(&before, &after, &plan.ops);
}

#[test]
fn nested_recreation_inside_top_root_before_subtree_needs_no_destroy() {
    // `mid` is a nested recreation key inside the recreated subtree of top
    // root `outer`, and its old incarnation sits inside `outer`'s before
    // subtree, so `outer`'s recreation covers it completely.
    let before = tree(vec![
        node("root", None, column()),
        node("outer", Some("root"), column()),
        node("mid", Some("outer"), column()),
        node("leaf", Some("mid"), text("same")),
    ]);
    let after = tree(vec![
        node("root", None, column()),
        node("outer", Some("root"), row()),
        node("mid", Some("outer"), row()),
        node("leaf", Some("mid"), text("same")),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    assert!(
        !plan
            .ops
            .iter()
            .any(|op| matches!(op, DiffOp::DestroySubtree { .. })),
        "no explicit destruction: outer recreation covers the whole before subtree"
    );
    assert_eq!(
        plan.ops
            .iter()
            .filter(|op| matches!(op, DiffOp::RecreateSubtree { key, .. } if key == "outer"))
            .count(),
        1,
        "only the top recreation root recreates"
    );
    assert!(
        !plan.ops.iter().any(|op| matches!(
            op,
            DiffOp::RecreateSubtree { key, .. } if key == "mid"
        )),
        "nested recreation key never emits its own recreation"
    );
    assert_plan_applies_without_duplicate_live_keys(&before, &after, &plan.ops);
}

#[test]
fn nested_recreation_outside_top_root_before_subtree_destroys_up_front() {
    // `z` moves under `mid`, which is itself a nested recreation key inside
    // top root `t`. `z`'s old incarnation is outside `t`'s before subtree,
    // so it is explicitly destroyed even though it nests two levels deep.
    let before = tree(vec![
        node("root", None, column()),
        node("t", Some("root"), column()),
        node("mid", Some("t"), column()),
        node("donor", Some("root"), column()),
        node("z", Some("donor"), text("same")),
    ]);
    let after = tree(vec![
        node("root", None, column()),
        node("t", Some("root"), row()),
        node("mid", Some("t"), row()),
        node("z", Some("mid"), text("same")),
        node("donor", Some("root"), column()),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    let destroy_index = plan
        .ops
        .iter()
        .position(|op| matches!(op, DiffOp::DestroySubtree { key } if key == "z"))
        .expect("z old incarnation is explicitly destroyed");
    let recreate_index = plan
        .ops
        .iter()
        .position(|op| matches!(op, DiffOp::RecreateSubtree { key, .. } if key == "t"))
        .expect("top root t recreates");
    assert!(destroy_index < recreate_index);
    assert!(
        !plan.ops.iter().any(|op| matches!(
            op,
            DiffOp::DestroySubtree { key } if key == "mid"
        )),
        "mid stays inside t's before subtree and needs no destroy"
    );
    assert_eq!(
        plan.ops
            .iter()
            .filter(|op| matches!(op, DiffOp::RecreateSubtree { .. }))
            .count(),
        1,
        "only the top recreation root recreates"
    );
    assert_destructions_precede_creations(&plan.ops);
    assert_no_duplicate_destructions(&plan.ops);
    assert_plan_applies_without_duplicate_live_keys(&before, &after, &plan.ops);
}

#[test]
fn model_application_holds_for_existing_regression_cases() {
    let before = tree(vec![
        node("root", None, column()),
        node("outer", Some("root"), column()),
        node("holder", Some("outer"), column()),
        node("moved", Some("holder"), text("same")),
        node("panel", Some("root"), column()),
    ]);
    let after = tree(vec![
        node("root", None, column()),
        node("panel", Some("root"), row()),
        node("moved", Some("panel"), text("same")),
        node("outer", Some("root"), row()),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    assert_plan_applies_without_duplicate_live_keys(&before, &after, &plan.ops);

    let before = tree(vec![
        node("root", None, column()),
        node("left", Some("root"), column()),
        node("moved", Some("left"), text("same")),
        node("right", Some("root"), column()),
    ]);
    let after = tree(vec![
        node("root", None, column()),
        node("left", Some("root"), row()),
        node("right", Some("root"), row()),
        node("moved", Some("right"), text("same")),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    assert_plan_applies_without_duplicate_live_keys(&before, &after, &plan.ops);
}

fn random_u64(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

fn random_widget(state: &mut u64, root: bool) -> Widget {
    if root {
        return if random_u64(state).is_multiple_of(2) {
            column()
        } else {
            row()
        };
    }
    match random_u64(state) % 5 {
        0 => Widget::Column {
            gap: (random_u64(state) % 3) as u32,
            grow: random_u64(state).is_multiple_of(2),
        },
        1 => Widget::Row {
            gap: (random_u64(state) % 3) as u32,
            grow: random_u64(state).is_multiple_of(2),
        },
        2 => Widget::Text {
            text: if random_u64(state).is_multiple_of(2) {
                "x".to_owned()
            } else {
                "y".to_owned()
            },
            tone: if random_u64(state).is_multiple_of(2) {
                Tone::Default
            } else {
                Tone::Muted
            },
        },
        3 => Widget::Button {
            label: if random_u64(state).is_multiple_of(2) {
                "a".to_owned()
            } else {
                "b".to_owned()
            },
            enabled: random_u64(state).is_multiple_of(2),
        },
        _ => Widget::Input {
            placeholder: if random_u64(state).is_multiple_of(2) {
                "p".to_owned()
            } else {
                "q".to_owned()
            },
            enabled: random_u64(state).is_multiple_of(2),
        },
    }
}

fn random_valid_tree(state: &mut u64) -> ViewTree {
    let mut nodes = vec![node("k0", None, random_widget(state, true))];
    for index in 1..8 {
        if random_u64(state).is_multiple_of(3) {
            continue;
        }
        let containers: Vec<usize> = nodes
            .iter()
            .enumerate()
            .filter_map(|(node_index, node)| {
                matches!(node.widget, Widget::Column { .. } | Widget::Row { .. })
                    .then_some(node_index)
            })
            .collect();
        let parent_index = containers[(random_u64(state) % containers.len() as u64) as usize];
        let parent = nodes[parent_index].key.clone();
        let key = format!("k{index}");
        let widget = random_widget(state, false);
        nodes.push(node(&key, Some(&parent), widget));
    }
    tree(nodes)
}

#[test]
fn model_application_holds_for_deterministic_random_trees() {
    let mut seed = 0x5eed_5eed_5eed_5eed;
    for _case in 0..3000 {
        let before = random_valid_tree(&mut seed);
        let after = random_valid_tree(&mut seed);
        validate_tree(&before).expect("generated before tree is valid");
        validate_tree(&after).expect("generated after tree is valid");
        let plan = diff_trees(Some(&before), &after).expect("valid trees");
        assert_destructions_precede_creations(&plan.ops);
        assert_no_duplicate_destructions(&plan.ops);
        assert_plan_applies_without_duplicate_live_keys(&before, &after, &plan.ops);
    }
}
