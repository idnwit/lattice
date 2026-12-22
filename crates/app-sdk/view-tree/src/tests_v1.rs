use crate::{
    CELL_MODEL_UNICODE_VERSION, CellRange, CursorShape, DiffOp, HostView, Line, MAX_CELL_BYTES,
    MAX_HOST_VIEW_KIND_BYTES, MAX_HOST_VIEW_PAYLOAD_BYTES, MAX_LINES, MAX_RUN_TEXT_BYTES,
    MAX_TERMINAL_COLS, MAX_TERMINAL_FONT_SIZE, MAX_TERMINAL_ROWS, MAX_TREE_BYTES,
    MIN_TERMINAL_FONT_SIZE, Run, Surface, TerminalCursor, Tone, TreeDecode, ViewNode, ViewTree,
    ViewTreeError, Widget, cells, decode_tree, diff_trees, encode_tree, monospace_width,
    partition_surfaces, validate_tree,
};

fn node(key: &str, parent: Option<&str>, widget: Widget) -> ViewNode {
    ViewNode {
        key: key.to_owned(),
        parent: parent.map(str::to_owned),
        widget,
    }
}

fn v1(nodes: Vec<ViewNode>) -> ViewTree {
    ViewTree {
        vocabulary_version: 1,
        nodes,
    }
}

fn root_v1(widget: Widget) -> ViewTree {
    v1(vec![node("r", None, widget)])
}

fn run(text: &str, tone: Tone) -> Run {
    Run {
        text: text.to_owned(),
        tone,
        bg: None,
        attrs: 0,
    }
}

fn line(runs: Vec<Run>) -> Line {
    Line { runs }
}

fn cursor() -> TerminalCursor {
    TerminalCursor {
        row: 0,
        col: 0,
        visible: true,
        shape: CursorShape::Block,
        blink: true,
    }
}

fn terminal(cols: u32, rows: u32, lines: Vec<Line>) -> Widget {
    Widget::Terminal {
        cols,
        rows,
        lines,
        cursor: cursor(),
        font_size: 12,
    }
}

fn lines_widget(lines: Vec<Line>) -> Widget {
    Widget::Lines { lines }
}

fn host_view(kind: &str, payload: Vec<u8>) -> Widget {
    Widget::HostView {
        view: HostView {
            kind: kind.to_owned(),
            payload,
        },
    }
}

#[test]
fn v1_constants_match_the_contract() {
    assert_eq!(MAX_TREE_BYTES, 2_097_152);
    assert_eq!(MAX_TERMINAL_COLS, 256);
    assert_eq!(MAX_TERMINAL_ROWS, 96);
    assert_eq!(MAX_CELL_BYTES, 32);
    assert_eq!(MAX_LINES, 4_096);
    assert_eq!(MAX_RUN_TEXT_BYTES, 8_192);
    assert_eq!(MAX_HOST_VIEW_KIND_BYTES, 64);
    assert_eq!(MAX_HOST_VIEW_PAYLOAD_BYTES, 65_536);
    assert_eq!(CELL_MODEL_UNICODE_VERSION, (15, 1, 0));
    assert_eq!(MIN_TERMINAL_FONT_SIZE, 8);
    assert_eq!(MAX_TERMINAL_FONT_SIZE, 32);
}

#[test]
fn v0_golden_and_v1_appended_widget_goldens() {
    let minimal_v0 = ViewTree {
        vocabulary_version: 0,
        nodes: vec![node(
            "r",
            None,
            Widget::Column {
                gap: 0,
                grow: false,
            },
        )],
    };
    assert_eq!(encode_tree(&minimal_v0), [0, 1, 1, 114, 0, 0, 0, 0]);
    assert_eq!(
        encode_tree(&root_v1(lines_widget(Vec::new()))),
        [1, 1, 1, 114, 0, 5, 0]
    );
    assert_eq!(
        encode_tree(&root_v1(terminal(1, 1, vec![line(Vec::new())]))),
        [1, 1, 1, 114, 0, 6, 1, 1, 1, 0, 0, 0, 1, 1, 1, 12]
    );
    assert_eq!(
        encode_tree(&root_v1(host_view("web_file", Vec::new()))),
        [
            1, 1, 1, 114, 0, 7, 8, 119, 101, 98, 95, 102, 105, 108, 101, 0
        ]
    );
}

#[test]
fn tone_v1_tags_encode_append_only() {
    let cases = [
        (Tone::Term, vec![2]),
        (Tone::Dim, vec![3]),
        (Tone::Accent, vec![4]),
        (Tone::Base, vec![5]),
        (Tone::Ansi(15), vec![6, 15]),
        (Tone::Rgb { r: 1, g: 2, b: 3 }, vec![7, 1, 2, 3]),
    ];
    for (tone, tail) in cases {
        let tree = root_v1(lines_widget(vec![line(vec![run("x", tone)])]));
        let mut want = vec![1, 1, 1, 114, 0, 5, 1, 1, 1, 120];
        want.extend(tail);
        want.extend([0, 0]);
        assert_eq!(encode_tree(&tree), want, "tone={tone:?}");
        assert_eq!(decode_tree(&want), TreeDecode::Accepted(tree));
    }
}

#[test]
fn cursor_shapes_encode_in_normative_order() {
    let shapes = [
        (CursorShape::Default, 0_u8),
        (CursorShape::Block, 1),
        (CursorShape::Underline, 2),
        (CursorShape::Bar, 3),
    ];
    for (shape, tag) in shapes {
        let mut cursor = cursor();
        cursor.shape = shape;
        let tree = root_v1(Widget::Terminal {
            cols: 1,
            rows: 1,
            lines: vec![line(Vec::new())],
            cursor,
            font_size: 12,
        });
        let bytes = encode_tree(&tree);
        assert_eq!(bytes.get(13), Some(&tag), "shape={shape:?}");
        assert_eq!(decode_tree(&bytes), TreeDecode::Accepted(tree));
    }
}

#[test]
fn version_one_trees_roundtrip_all_appended_widgets() {
    let tree = v1(vec![
        node("root", None, Widget::Column { gap: 1, grow: true }),
        node(
            "lines",
            Some("root"),
            lines_widget(vec![
                line(Vec::new()),
                line(vec![
                    Run {
                        text: "hi".to_owned(),
                        tone: Tone::Term,
                        bg: Some(Tone::Base),
                        attrs: 0b0011,
                    },
                    Run {
                        text: "😀".to_owned(),
                        tone: Tone::Ansi(2),
                        bg: Some(Tone::Rgb { r: 1, g: 2, b: 3 }),
                        attrs: 0,
                    },
                ]),
            ]),
        ),
        node(
            "term",
            Some("root"),
            terminal(4, 1, vec![line(vec![run("ok", Tone::Accent)])]),
        ),
        node("host", Some("root"), host_view("media", vec![0, 1, 2])),
    ]);
    let bytes = encode_tree(&tree);
    assert_eq!(decode_tree(&bytes), TreeDecode::Accepted(tree));
}

#[test]
fn version_gate_accepts_one_and_rejects_v1_tags_in_v0() {
    assert_eq!(
        decode_tree(&[1, 1, 1, 114, 0, 5, 0]),
        TreeDecode::Accepted(root_v1(lines_widget(Vec::new())))
    );
    assert_eq!(
        decode_tree(&[2, 0, 1]),
        TreeDecode::Incompatible {
            vocabulary_version: 2
        }
    );
    let v0_lines = ViewTree {
        vocabulary_version: 0,
        nodes: vec![node("r", None, lines_widget(Vec::new()))],
    };
    assert_eq!(
        decode_tree(&encode_tree(&v0_lines)),
        TreeDecode::Malformed(ViewTreeError::Decode)
    );
    let v0_tone = ViewTree {
        vocabulary_version: 0,
        nodes: vec![node(
            "r",
            None,
            Widget::Text {
                text: String::new(),
                tone: Tone::Term,
            },
        )],
    };
    assert_eq!(
        decode_tree(&encode_tree(&v0_tone)),
        TreeDecode::Malformed(ViewTreeError::Decode)
    );
}

#[test]
fn v1_unknown_tags_trailing_and_noncanonical_bytes_reject() {
    let mut unknown_widget = encode_tree(&root_v1(lines_widget(Vec::new())));
    unknown_widget[5] = 8;
    assert_eq!(
        decode_tree(&unknown_widget),
        TreeDecode::Malformed(ViewTreeError::Decode)
    );
    let mut unknown_tone = encode_tree(&root_v1(Widget::Text {
        text: String::new(),
        tone: Tone::Default,
    }));
    unknown_tone[7] = 8;
    assert_eq!(
        decode_tree(&unknown_tone),
        TreeDecode::Malformed(ViewTreeError::Decode)
    );
    let mut bad_cursor = encode_tree(&root_v1(terminal(1, 1, vec![line(Vec::new())])));
    bad_cursor[13] = 4;
    assert_eq!(
        decode_tree(&bad_cursor),
        TreeDecode::Malformed(ViewTreeError::Decode)
    );
    let mut trailing = encode_tree(&root_v1(lines_widget(Vec::new())));
    trailing.push(0);
    assert_eq!(
        decode_tree(&trailing),
        TreeDecode::Malformed(ViewTreeError::Decode)
    );
    let mut nonminimal = encode_tree(&root_v1(lines_widget(Vec::new())));
    nonminimal[0] = 0x81;
    nonminimal.insert(1, 0x00);
    assert_eq!(
        decode_tree(&nonminimal),
        TreeDecode::Malformed(ViewTreeError::Decode)
    );
}

#[test]
fn run_cell_model_widths_follow_unicode_15_1() {
    let cases = [
        ("a", 1, 1),
        ("é", 1, 1),
        ("e\u{0301}", 1, 1),
        ("中", 2, 1),
        ("😀", 2, 1),
        ("👨\u{200D}👩\u{200D}👧", 2, 1),
        ("🇺🇸", 2, 1),
        ("가", 2, 1),
        ("\u{0915}\u{094D}\u{0937}", 1, 1),
        ("a\u{200B}", 1, 1),
    ];
    for (text, width, count) in cases {
        assert_eq!(
            monospace_width(text).expect("valid cell text"),
            width,
            "width of {text:?}"
        );
        assert_eq!(
            cells(text).expect("valid cell text").len(),
            count,
            "cells of {text:?}"
        );
    }
    let isolated = cells("\u{0301}").expect("discarded isolated mark");
    assert!(isolated.is_empty(), "isolated zero-width occupies no cell");
    assert_eq!(monospace_width("\u{0301}").expect("valid"), 0);
    let leading = cells("\u{0301}a").expect("valid");
    assert_eq!(leading.len(), 1);
    assert_eq!(leading.first().map(|cell| cell.text()), Some("a"));
}

#[test]
fn cell_model_rejects_controls_and_oversized_clusters() {
    for text in [
        "\0",
        "\n",
        "\r",
        "\u{1b}",
        "\u{7f}",
        "\u{85}",
        "\u{2028}",
        "\u{2029}",
        "\u{2065}",
        "\u{FFF0}",
        "\u{E0000}",
    ] {
        assert_eq!(
            cells(text),
            Err(ViewTreeError::ControlCharacter),
            "text={text:?}"
        );
    }
    let oversized = format!("a{}", "\u{0301}".repeat(16));
    assert!(oversized.len() > MAX_CELL_BYTES);
    assert_eq!(
        cells(&oversized),
        Err(ViewTreeError::Bound { what: "cell-bytes" })
    );
    let at_bound = format!("a{}", "\u{0301}".repeat(15));
    assert_eq!(at_bound.len(), 31);
    assert_eq!(monospace_width(&at_bound), Ok(1));
}

#[test]
fn zero_width_other_scalars_attach_and_preserve_text() {
    let scalars = [
        '\u{102B}',
        '\u{102C}',
        '\u{1038}',
        '\u{1062}',
        '\u{1063}',
        '\u{1064}',
        '\u{1A61}',
        '\u{1A63}',
        '\u{1A64}',
        '\u{AA7B}',
        '\u{11720}',
        '\u{11721}',
    ];
    for scalar in scalars {
        let text = format!("a{scalar}b");
        let got = cells(&text).expect("valid cell text");
        assert_eq!(got.len(), 2, "scalar={:#x}", u32::from(scalar));
        assert_eq!(
            got[0].text(),
            format!("a{scalar}"),
            "scalar={:#x}",
            u32::from(scalar)
        );
        assert_eq!(got[0].width(), 1, "scalar={:#x}", u32::from(scalar));
        assert_eq!(got[1].text(), "b", "scalar={:#x}", u32::from(scalar));
        let trailing = format!("a{scalar}");
        let trailing_cells = cells(&trailing).expect("valid trailing mark");
        assert_eq!(trailing_cells.len(), 1, "scalar={:#x}", u32::from(scalar));
        assert_eq!(
            trailing_cells[0].text(),
            trailing,
            "scalar={:#x}",
            u32::from(scalar)
        );
        let isolated = format!("{scalar}a");
        let isolated_cells = cells(&isolated).expect("valid leading mark");
        assert_eq!(isolated_cells.len(), 1, "scalar={:#x}", u32::from(scalar));
        assert_eq!(
            isolated_cells[0].text(),
            "a",
            "scalar={:#x}",
            u32::from(scalar)
        );
    }
}

#[test]
fn all_zero_width_scalars_preserve_cell_concatenation() {
    use crate::unicode::{Gcb, props};
    let mut checked = 0;
    for cp in 0..=0x10FFFF_u32 {
        let Some(scalar) = char::from_u32(cp) else {
            continue;
        };
        let value = props(scalar);
        if !value.zero_width {
            continue;
        }
        checked += 1;
        assert!(!value.control, "cp={cp:#x}");
        assert!(
            matches!(value.gcb, Gcb::Extend | Gcb::Zwj | Gcb::SpacingMark),
            "cp={cp:#x} gcb={:?}",
            value.gcb
        );
        let text = format!("a{scalar}b");
        let got = cells(&text).expect("valid cell text");
        assert_eq!(got.len(), 2, "cp={cp:#x}");
        let concat: String = got.iter().map(|cell| cell.text()).collect();
        assert_eq!(concat, text, "cp={cp:#x}");
    }
    assert!(checked > 0);
}

#[test]
fn run_validation_requires_exact_cell_concatenation() {
    let root = |text: &str| {
        v1(vec![node(
            "root",
            None,
            lines_widget(vec![line(vec![run(text, Tone::Default)])]),
        )])
    };
    assert_eq!(
        validate_tree(&root("\u{0301}")),
        Err(ViewTreeError::InvalidRun { what: "no-cells" })
    );
    assert_eq!(
        validate_tree(&root("\u{0301}a")),
        Err(ViewTreeError::InvalidRun {
            what: "not-concatenation"
        })
    );
    assert_eq!(
        validate_tree(&root(&"\u{0301}".repeat(MAX_RUN_TEXT_BYTES / 2))),
        Err(ViewTreeError::InvalidRun { what: "no-cells" })
    );
    assert_eq!(
        validate_tree(&root("a\u{102B}")),
        Ok(()),
        "zero-width Other attaches to the base cell"
    );
    let blank_with_zero_width = lines_widget(vec![line(vec![run("\u{0301}", Tone::Default)])]);
    assert_eq!(
        validate_tree(&root_v1(blank_with_zero_width)),
        Err(ViewTreeError::InvalidRun { what: "no-cells" })
    );
}

#[test]
fn run_validation_enforces_text_and_attr_rules() {
    let root = |runs| v1(vec![node("root", None, lines_widget(vec![line(runs)]))]);
    assert_eq!(
        validate_tree(&root(vec![run("", Tone::Default)])),
        Err(ViewTreeError::RunEmpty)
    );
    let long = "x".repeat(MAX_RUN_TEXT_BYTES + 1);
    assert_eq!(
        validate_tree(&root(vec![run(&long, Tone::Default)])),
        Err(ViewTreeError::Bound {
            what: "run-text-bytes"
        })
    );
    let mut attrs = run("x", Tone::Default);
    attrs.attrs = 0b0001_0000;
    assert_eq!(
        validate_tree(&root(vec![attrs])),
        Err(ViewTreeError::InvalidAttrs)
    );
    assert_eq!(
        validate_tree(&root(vec![run("a", Tone::Term), run("b", Tone::Term)])),
        Err(ViewTreeError::AdjacentRuns)
    );
    assert_eq!(
        validate_tree(&root(vec![run("a", Tone::Term), run("b", Tone::Accent)])),
        Ok(()),
        "distinct tone is not adjacent-identical"
    );
    let mut different_bg = run("b", Tone::Term);
    different_bg.bg = Some(Tone::Base);
    assert_eq!(
        validate_tree(&root(vec![run("a", Tone::Term), different_bg])),
        Ok(())
    );
}

#[test]
fn run_validation_enforces_tone_rules() {
    let root = |tone| {
        v1(vec![node(
            "root",
            None,
            lines_widget(vec![line(vec![run("a", tone)])]),
        )])
    };
    assert_eq!(
        validate_tree(&root(Tone::Ansi(16))),
        Err(ViewTreeError::InvalidTone)
    );
    assert_eq!(validate_tree(&root(Tone::Ansi(15))), Ok(()));
    assert_eq!(validate_tree(&root(Tone::Rgb { r: 0, g: 0, b: 0 })), Ok(()));
    let mut bad_bg = run("a", Tone::Default);
    bad_bg.bg = Some(Tone::Ansi(16));
    assert_eq!(
        validate_tree(&v1(vec![node(
            "root",
            None,
            lines_widget(vec![line(vec![bad_bg])]),
        )])),
        Err(ViewTreeError::InvalidTone)
    );
}

#[test]
fn lines_widget_bounds_and_blank_line_rules() {
    let too_many = lines_widget(vec![line(Vec::new()); MAX_LINES + 1]);
    assert_eq!(
        validate_tree(&root_v1(too_many)),
        Err(ViewTreeError::Bound { what: "lines" })
    );
    let at_max = lines_widget(vec![line(Vec::new()); MAX_LINES]);
    assert_eq!(validate_tree(&root_v1(at_max.clone())), Ok(()));
    assert_eq!(
        decode_tree(&encode_tree(&root_v1(at_max))),
        TreeDecode::Accepted(root_v1(lines_widget(vec![line(Vec::new()); MAX_LINES])))
    );
    assert_eq!(
        validate_tree(&root_v1(lines_widget(vec![line(Vec::new())]))),
        Ok(()),
        "blank line uses an empty runs list"
    );
}

#[test]
fn product_text_rejects_rgb_tone_but_accepts_v1_roles() {
    let text = |tone| {
        root_v1(Widget::Text {
            text: "x".to_owned(),
            tone,
        })
    };
    for tone in [
        Tone::Term,
        Tone::Dim,
        Tone::Accent,
        Tone::Base,
        Tone::Ansi(15),
    ] {
        assert_eq!(validate_tree(&text(tone)), Ok(()), "tone={tone:?}");
    }
    assert_eq!(
        validate_tree(&text(Tone::Rgb { r: 1, g: 2, b: 3 })),
        Err(ViewTreeError::InvalidTone)
    );
    assert_eq!(
        validate_tree(&text(Tone::Ansi(16))),
        Err(ViewTreeError::InvalidTone)
    );
}

#[test]
fn terminal_geometry_bounds_validation() {
    let valid = root_v1(terminal(
        4,
        2,
        vec![line(Vec::new()), line(vec![run("abcd", Tone::Term)])],
    ));
    assert_eq!(validate_tree(&valid), Ok(()));
    let zero_cols = root_v1(terminal(0, 1, vec![line(Vec::new())]));
    assert_eq!(
        validate_tree(&zero_cols),
        Err(ViewTreeError::Bound {
            what: "terminal-cols"
        })
    );
    let wide_cols = root_v1(terminal(MAX_TERMINAL_COLS + 1, 1, vec![line(Vec::new())]));
    assert_eq!(
        validate_tree(&wide_cols),
        Err(ViewTreeError::Bound {
            what: "terminal-cols"
        })
    );
    let zero_rows = root_v1(terminal(1, 0, Vec::new()));
    assert_eq!(
        validate_tree(&zero_rows),
        Err(ViewTreeError::Bound {
            what: "terminal-rows"
        })
    );
    let tall_rows = root_v1(terminal(
        1,
        MAX_TERMINAL_ROWS + 1,
        vec![line(Vec::new()); (MAX_TERMINAL_ROWS + 1) as usize],
    ));
    assert_eq!(
        validate_tree(&tall_rows),
        Err(ViewTreeError::Bound {
            what: "terminal-rows"
        })
    );
}

#[test]
fn terminal_lines_width_cursor_and_font_validation() {
    let wrong_lines = root_v1(terminal(4, 2, vec![line(Vec::new())]));
    assert_eq!(
        validate_tree(&wrong_lines),
        Err(ViewTreeError::InvalidTerminal { what: "line-rows" })
    );
    let too_wide = root_v1(terminal(3, 1, vec![line(vec![run("abcd", Tone::Term)])]));
    assert_eq!(
        validate_tree(&too_wide),
        Err(ViewTreeError::InvalidTerminal { what: "line-width" })
    );
    let wide_cells = root_v1(terminal(4, 1, vec![line(vec![run("中中", Tone::Term)])]));
    assert_eq!(
        validate_tree(&wide_cells),
        Ok(()),
        "two width-2 cells fill four columns"
    );
    let mut bad_cursor = terminal(2, 2, vec![line(Vec::new()), line(Vec::new())]);
    if let Widget::Terminal { cursor, .. } = &mut bad_cursor {
        cursor.row = 2;
    }
    assert_eq!(
        validate_tree(&root_v1(bad_cursor)),
        Err(ViewTreeError::InvalidTerminal { what: "cursor" })
    );
    for font_size in [7, 33] {
        let widget = Widget::Terminal {
            cols: 1,
            rows: 1,
            lines: vec![line(Vec::new())],
            cursor: cursor(),
            font_size,
        };
        assert_eq!(
            validate_tree(&root_v1(widget)),
            Err(ViewTreeError::InvalidTerminal { what: "font-size" }),
            "font_size={font_size}"
        );
    }
}

#[test]
fn worst_case_terminal_fits_the_tree_byte_bound() {
    let cell = format!("a{}", "\u{0301}".repeat(14));
    let cell = format!("{cell}\u{20D0}");
    assert_eq!(cell.len(), MAX_CELL_BYTES);
    let runs: Vec<Run> = (0..MAX_TERMINAL_COLS as usize)
        .map(|index| {
            let (tone, bg) = if index.is_multiple_of(2) {
                (
                    Tone::Rgb { r: 0, g: 0, b: 0 },
                    Some(Tone::Rgb { r: 1, g: 1, b: 1 }),
                )
            } else {
                (Tone::Rgb { r: 2, g: 2, b: 2 }, None)
            };
            Run {
                text: cell.clone(),
                tone,
                bg,
                attrs: (index % 2) as u8,
            }
        })
        .collect();
    assert_eq!(runs.len(), MAX_TERMINAL_COLS as usize);
    assert_eq!(monospace_width(&cell), Ok(1));
    let row = line(runs);
    let widget = terminal(
        MAX_TERMINAL_COLS,
        MAX_TERMINAL_ROWS,
        vec![row; MAX_TERMINAL_ROWS as usize],
    );
    let tree = root_v1(widget);
    assert_eq!(validate_tree(&tree), Ok(()));
    let bytes = encode_tree(&tree);
    assert!(
        bytes.len() <= MAX_TREE_BYTES,
        "VT-53: worst-case terminal fits MAX_TREE_BYTES, len={}",
        bytes.len()
    );
    let Widget::Terminal { lines, .. } = &tree.nodes[0].widget else {
        panic!("terminal root");
    };
    assert_eq!(lines[0].runs.len(), MAX_TERMINAL_COLS as usize);
}

#[test]
fn host_view_envelope_validation() {
    for kind in ["a", "web_file", "media1_preview", &"a".repeat(64)] {
        assert_eq!(
            validate_tree(&root_v1(host_view(kind, Vec::new()))),
            Ok(()),
            "kind={kind}"
        );
    }
    for kind in ["", "1a", "Web", "a-b", "a.b", "é", &"a".repeat(65)] {
        let result = validate_tree(&root_v1(host_view(kind, Vec::new())));
        assert!(result.is_err(), "kind={kind:?} result={result:?}");
        if kind.len() > 64 {
            assert_eq!(
                result,
                Err(ViewTreeError::Bound {
                    what: "host-view-kind-bytes"
                })
            );
        } else {
            assert_eq!(
                result,
                Err(ViewTreeError::InvalidHostViewKind),
                "kind={kind:?}"
            );
        }
    }
    let payload = vec![0_u8; MAX_HOST_VIEW_PAYLOAD_BYTES];
    assert_eq!(validate_tree(&root_v1(host_view("media", payload))), Ok(()));
    let payload = vec![0_u8; MAX_HOST_VIEW_PAYLOAD_BYTES + 1];
    assert_eq!(
        validate_tree(&root_v1(host_view("media", payload))),
        Err(ViewTreeError::Bound {
            what: "host-view-payload-bytes"
        })
    );
}

#[test]
fn v1_reconciliation_updates_in_place_except_host_view_kind() {
    let before = v1(vec![
        node(
            "root",
            None,
            Widget::Column {
                gap: 0,
                grow: false,
            },
        ),
        node(
            "lines",
            Some("root"),
            lines_widget(vec![line(vec![run("a", Tone::Term)])]),
        ),
        node(
            "term",
            Some("root"),
            terminal(2, 1, vec![line(vec![run("a", Tone::Term)])]),
        ),
        node("host", Some("root"), host_view("media", vec![1])),
    ]);
    let after = v1(vec![
        node(
            "root",
            None,
            Widget::Column {
                gap: 0,
                grow: false,
            },
        ),
        node(
            "lines",
            Some("root"),
            lines_widget(vec![line(vec![run("b", Tone::Accent)])]),
        ),
        node(
            "term",
            Some("root"),
            terminal(3, 1, vec![line(vec![run("b", Tone::Accent)])]),
        ),
        node("host", Some("root"), host_view("media", vec![2])),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    for key in ["lines", "term", "host"] {
        assert!(
            plan.ops
                .iter()
                .any(|op| matches!(op, DiffOp::UpdateNode { key: got, .. } if got == key)),
            "case={key} updates in place"
        );
    }
    assert!(
        !plan
            .ops
            .iter()
            .any(|op| matches!(op, DiffOp::RecreateSubtree { .. })),
        "no recreation without kind change"
    );
}

#[test]
fn host_view_kind_change_recreates_subtree() {
    let root = || {
        node(
            "root",
            None,
            Widget::Column {
                gap: 0,
                grow: false,
            },
        )
    };
    let before_host = v1(vec![
        root(),
        node("host", Some("root"), host_view("media", vec![2])),
    ]);
    let kind_changed = v1(vec![
        root(),
        node("host", Some("root"), host_view("web_file", vec![2])),
    ]);
    let plan = diff_trees(Some(&before_host), &kind_changed).expect("valid trees");
    assert!(
        plan.ops.iter().any(|op| matches!(
            op,
            DiffOp::RecreateSubtree { key, .. } if key == "host"
        )),
        "VE-37: host_view kind change recreates"
    );
    assert!(
        !plan
            .ops
            .iter()
            .any(|op| matches!(op, DiffOp::UpdateNode { key, .. } if key == "host")),
        "recreation suppresses in-place update"
    );
}

#[test]
fn v1_widget_properties_and_parent_changes_follow_reconciliation_rules() {
    let before = v1(vec![
        node(
            "root",
            None,
            Widget::Column {
                gap: 0,
                grow: false,
            },
        ),
        node("child", Some("root"), lines_widget(vec![line(Vec::new())])),
    ]);
    let after = v1(vec![
        node(
            "root",
            None,
            Widget::Column {
                gap: 0,
                grow: false,
            },
        ),
        node(
            "child",
            Some("root"),
            terminal(1, 1, vec![line(Vec::new())]),
        ),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("valid trees");
    assert!(plan.ops.iter().any(|op| matches!(
        op,
        DiffOp::RecreateSubtree { key, .. } if key == "child"
    )));
}

#[test]
fn v1_surfaces_remain_structural() {
    let tree = v1(vec![
        node(
            "root",
            None,
            Widget::Column {
                gap: 0,
                grow: false,
            },
        ),
        node("term", Some("root"), terminal(1, 1, vec![line(Vec::new())])),
        node("host", Some("root"), host_view("media", Vec::new())),
    ]);
    let partition = partition_surfaces(&tree).expect("valid tree");
    assert_eq!(partition.main, ["root", "term", "host"]);
    assert_eq!(crate::surface_of(&tree, "term"), Ok(Some(Surface::Main)));
}

#[test]
fn v1_error_codes_are_stable() {
    assert_eq!(ViewTreeError::RunEmpty.code(), "view_tree.run_empty");
    assert_eq!(
        ViewTreeError::InvalidRun { what: "no-cells" }.code(),
        "view_tree.invalid_run"
    );
    assert_eq!(
        ViewTreeError::AdjacentRuns.code(),
        "view_tree.adjacent_runs"
    );
    assert_eq!(
        ViewTreeError::ControlCharacter.code(),
        "view_tree.control_character"
    );
    assert_eq!(
        ViewTreeError::InvalidAttrs.code(),
        "view_tree.invalid_attrs"
    );
    assert_eq!(ViewTreeError::InvalidTone.code(), "view_tree.invalid_tone");
    assert_eq!(
        ViewTreeError::InvalidTerminal { what: "cursor" }.code(),
        "view_tree.invalid_terminal"
    );
    assert_eq!(
        ViewTreeError::InvalidHostViewKind.code(),
        "view_tree.invalid_host_view_kind"
    );
}

#[test]
fn deterministic_v1_diff_property_smoke() {
    let mut seed = 0x1234_5678_9abc_def0_u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let root = || {
        node(
            "root",
            None,
            Widget::Column {
                gap: 0,
                grow: false,
            },
        )
    };
    for _case in 0..200 {
        let kind = if next().is_multiple_of(2) {
            "media"
        } else {
            "web_file"
        };
        let payload = if next().is_multiple_of(2) {
            vec![1]
        } else {
            vec![2]
        };
        let before = v1(vec![
            root(),
            node("host", Some("root"), host_view(kind, payload)),
        ]);
        let next_kind = if next().is_multiple_of(2) {
            "media"
        } else {
            "web_file"
        };
        let after = v1(vec![
            root(),
            node("host", Some("root"), host_view(next_kind, vec![3])),
        ]);
        validate_tree(&before).expect("valid before");
        validate_tree(&after).expect("valid after");
        let plan = diff_trees(Some(&before), &after).expect("diff succeeds");
        let kind_changed = matches!(
            (&before.nodes[1].widget, &after.nodes[1].widget),
            (Widget::HostView { view: a }, Widget::HostView { view: b })
                if a.kind != b.kind
        );
        let recreated = plan
            .ops
            .iter()
            .any(|op| matches!(op, DiffOp::RecreateSubtree { key, .. } if key == "host"));
        assert_eq!(recreated, kind_changed);
    }
}

#[test]
fn tree_row_round_trips_and_uses_variant_index_8() {
    let row = Widget::TreeRow {
        label: "src".to_owned(),
        depth: 1,
        kind: crate::TreeRowKind::Dir { expanded: true },
        selected: true,
        dirty: true,
        enabled: true,
    };
    let tree = v1(vec![
        node(
            "root",
            None,
            Widget::Column {
                gap: 0,
                grow: false,
            },
        ),
        node("r1", Some("root"), row),
        node(
            "r2",
            Some("root"),
            Widget::TreeRow {
                label: "lib.rs".to_owned(),
                depth: 2,
                kind: crate::TreeRowKind::File,
                selected: false,
                dirty: false,
                enabled: true,
            },
        ),
        node(
            "r3",
            Some("root"),
            Widget::TreeRow {
                label: "link".to_owned(),
                depth: 2,
                kind: crate::TreeRowKind::Symlink,
                selected: false,
                dirty: false,
                enabled: false,
            },
        ),
    ]);
    let bytes = encode_tree(&tree);
    assert_eq!(decode_tree(&bytes), TreeDecode::Accepted(tree));
    assert_eq!(
        postcard::to_allocvec(&Widget::TreeRow {
            label: String::new(),
            depth: 0,
            kind: crate::TreeRowKind::File,
            selected: false,
            dirty: false,
            enabled: true,
        })
        .expect("serialize")[0],
        8
    );
}

#[test]
fn tree_row_rejected_in_v0_and_enforces_bounds() {
    let root = || {
        node(
            "root",
            None,
            Widget::Column {
                gap: 0,
                grow: false,
            },
        )
    };
    let row = |label: String, depth: u8| Widget::TreeRow {
        label,
        depth,
        kind: crate::TreeRowKind::File,
        selected: false,
        dirty: false,
        enabled: true,
    };
    let v0_tree = ViewTree {
        vocabulary_version: 0,
        nodes: vec![
            root(),
            node("row", Some("root"), row("main.rs".to_owned(), 0)),
        ],
    };
    assert_eq!(validate_tree(&v0_tree), Err(ViewTreeError::Decode));

    let long_label = v1(vec![
        root(),
        node(
            "row",
            Some("root"),
            row("a".repeat(crate::MAX_WIDGET_PROP_BYTES + 1), 0),
        ),
    ]);
    assert_eq!(
        validate_tree(&long_label),
        Err(ViewTreeError::Bound {
            what: "widget-prop-bytes"
        })
    );

    let max_depth = u8::try_from(crate::MAX_TREE_DEPTH).expect("fits u8");
    let too_deep = v1(vec![
        root(),
        node("row", Some("root"), row("deep".to_owned(), max_depth + 1)),
    ]);
    assert_eq!(
        validate_tree(&too_deep),
        Err(ViewTreeError::Bound {
            what: "tree-row-depth"
        })
    );
}

#[test]
fn tree_row_updates_in_place_on_diff() {
    let root = || {
        node(
            "root",
            None,
            Widget::Column {
                gap: 0,
                grow: false,
            },
        )
    };
    let before = v1(vec![
        root(),
        node(
            "row",
            Some("root"),
            Widget::TreeRow {
                label: "src".to_owned(),
                depth: 0,
                kind: crate::TreeRowKind::Dir { expanded: false },
                selected: false,
                dirty: false,
                enabled: true,
            },
        ),
    ]);
    let after_widget = Widget::TreeRow {
        label: "src".to_owned(),
        depth: 0,
        kind: crate::TreeRowKind::Dir { expanded: true },
        selected: true,
        dirty: true,
        enabled: true,
    };
    let after = v1(vec![
        root(),
        node("row", Some("root"), after_widget.clone()),
    ]);
    let plan = diff_trees(Some(&before), &after).expect("diff succeeds");
    assert_eq!(
        plan.ops,
        vec![DiffOp::UpdateNode {
            key: "row".to_owned(),
            widget: after_widget,
        }]
    );
}

fn selection(start_row: u32, start_col: u32, end_row: u32, end_col: u32) -> CellRange {
    CellRange {
        start_row,
        start_col,
        end_row,
        end_col,
    }
}

fn terminal_view(scrolled_rows: u32, new_rows: u32, selection: Option<CellRange>) -> Widget {
    Widget::TerminalView {
        cols: 4,
        rows: 2,
        lines: vec![line(vec![run("ab", Tone::Term)]), line(Vec::new())],
        cursor: cursor(),
        font_size: 12,
        scrolled_rows,
        new_rows,
        selection,
    }
}

#[test]
fn terminal_view_round_trips_and_uses_variant_index_9() {
    let tree = root_v1(terminal_view(3, 2, Some(selection(0, 1, 1, 4))));
    assert_eq!(decode_tree(&encode_tree(&tree)), TreeDecode::Accepted(tree));
    assert_eq!(
        postcard::to_allocvec(&terminal_view(0, 0, None)).expect("serialize")[0],
        9
    );
}

#[test]
fn terminal_view_is_rejected_in_vocabulary_v0() {
    let tree = ViewTree {
        vocabulary_version: 0,
        nodes: vec![node("r", None, terminal_view(0, 0, None))],
    };
    assert_eq!(validate_tree(&tree), Err(ViewTreeError::Decode));
}

#[test]
fn terminal_view_keeps_terminal_bounds() {
    let mut widget = terminal_view(0, 0, None);
    if let Widget::TerminalView { rows, .. } = &mut widget {
        *rows = 3;
    }
    assert_eq!(
        validate_tree(&root_v1(widget)),
        Err(ViewTreeError::InvalidTerminal { what: "line-rows" })
    );
}

#[test]
fn terminal_view_validates_scroll_and_selection() {
    let cases = [
        ("live-new-rows", terminal_view(0, 1, None), "new-rows"),
        (
            "row",
            terminal_view(0, 0, Some(selection(0, 0, 2, 1))),
            "selection",
        ),
        (
            "start-row",
            terminal_view(0, 0, Some(selection(2, 0, 2, 1))),
            "selection",
        ),
        (
            "col",
            terminal_view(0, 0, Some(selection(0, 0, 0, 5))),
            "selection",
        ),
        (
            "start-col",
            terminal_view(0, 0, Some(selection(0, 5, 1, 1))),
            "selection",
        ),
        (
            "empty",
            terminal_view(0, 0, Some(selection(1, 2, 1, 2))),
            "selection",
        ),
        (
            "reversed",
            terminal_view(0, 0, Some(selection(1, 0, 0, 2))),
            "selection",
        ),
    ];
    for (case, widget, what) in cases {
        assert_eq!(
            validate_tree(&root_v1(widget)),
            Err(ViewTreeError::InvalidTerminal { what }),
            "case={case}"
        );
    }
    for widget in [
        terminal_view(5, 0, Some(selection(0, 4, 1, 1))),
        terminal_view(5, 5, None),
    ] {
        assert_eq!(validate_tree(&root_v1(widget)), Ok(()));
    }
}

#[test]
fn terminal_view_updates_in_place_on_diff() {
    let before = root_v1(terminal_view(0, 0, None));
    let after_widget = terminal_view(1, 0, Some(selection(0, 0, 0, 1)));
    let after = root_v1(after_widget.clone());
    let plan = diff_trees(Some(&before), &after).expect("diff succeeds");
    assert_eq!(
        plan.ops,
        vec![DiffOp::UpdateNode {
            key: "r".to_owned(),
            widget: after_widget,
        }]
    );
}
