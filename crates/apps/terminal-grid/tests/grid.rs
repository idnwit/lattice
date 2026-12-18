//! Golden, validation, apply, diff, and boundary tests of `GridScreen` v1.

#![expect(
    clippy::expect_used,
    reason = "tests construct fixed valid fixtures with expect"
)]

use flate2::{Compress, Compression, FlushCompress, Status};
use lattice_sync_state::{DomainNode, DomainType, Node, decode_node, encode_node};
use lattice_terminal_grid::{
    ATTR_BOLD, ATTR_DIM, ATTR_INVERSE, ATTR_ITALIC, ATTR_RESERVED_MASK, ATTR_UNDERLINE, Color,
    Cursor, CursorShape, EraseOp, GRID_SCREEN_TYPE_NAME, GRID_SCREEN_V2_VERSION,
    GRID_SCREEN_VERSION, GridError, GridOp, GridPatch, GridScreenDomain, GridScreenDomainV2,
    MAX_CELL_BYTES, MAX_GRID_COLS, MAX_GRID_PATCH_BYTES, MAX_GRID_PATCH_OPS, MAX_GRID_ROWS,
    MAX_GRID_SNAPSHOT_BYTES, MAX_SYNC_UPDATE_HOLD, Row, Run, ScrollOp, Size, Snapshot, WriteOp,
    apply_patch, apply_patch_bytes, apply_patch_v2_bytes, decode_patch, decode_patch_v2,
    decode_snapshot, diff_snapshots, encode_patch, encode_patch_v2, encode_snapshot,
    grid_screen_domain, grid_screen_domain_v2, grid_screen_registry,
};

fn run(text: &str, fg: Color, bg: Color, attrs: u8) -> Run {
    Run::try_new(text, fg, bg, attrs).expect("valid test run")
}

fn plain(text: &str) -> Run {
    run(text, Color::Default, Color::Default, 0)
}

fn row(runs: Vec<Run>) -> Row {
    Row::try_new(runs).expect("valid test row")
}

fn cursor(row: u32, col: u32) -> Cursor {
    Cursor::new(row, col, true, CursorShape::Default, false)
}

fn snapshot(cols: u32, rows: Vec<Row>, cursor: Cursor) -> Snapshot {
    let size = Size::try_new(cols, u32::try_from(rows.len()).expect("row count fits u32"))
        .expect("valid snapshot size");
    Snapshot::try_new(size, rows, cursor).expect("valid snapshot")
}

fn blank_snapshot(cols: u32, rows: u32) -> Snapshot {
    let size = Size::try_new(cols, rows).expect("valid size");
    let blank_rows = (0..rows).map(|_| Row::blank()).collect();
    Snapshot::try_new(size, blank_rows, cursor(0, 0)).expect("valid blank snapshot")
}

fn patch(ops: Vec<GridOp>) -> GridPatch {
    GridPatch::try_new(ops).expect("valid test patch")
}

fn write(row: u32, col: u32, len: u32, runs: Vec<Run>) -> GridOp {
    GridOp::Write(WriteOp::try_new(row, col, len, runs).expect("valid write op"))
}

fn erase(row: u32, col: u32, len: u32) -> GridOp {
    GridOp::Erase(EraseOp::try_new(row, col, len).expect("valid erase op"))
}

fn scroll_up(top: u32, bottom: u32, n: u32) -> GridOp {
    GridOp::ScrollUp(ScrollOp::try_new(top, bottom, n).expect("valid scroll op"))
}

fn scroll_down(top: u32, bottom: u32, n: u32) -> GridOp {
    GridOp::ScrollDown(ScrollOp::try_new(top, bottom, n).expect("valid scroll op"))
}

fn row_texts(snapshot: &Snapshot, row: usize) -> Vec<String> {
    snapshot.rows()[row]
        .runs()
        .iter()
        .map(|run| run.text().to_owned())
        .collect()
}

// --- golden canonical bytes ---

#[test]
fn minimal_snapshot_has_golden_bytes() {
    let snap = snapshot(
        1,
        vec![Row::blank()],
        Cursor::new(0, 0, true, CursorShape::Default, false),
    );
    let bytes = encode_snapshot(&snap);
    assert_eq!(bytes, [1, 1, 1, 0, 0, 0, 1, 0, 0], "case=minimal");
    assert_eq!(
        decode_snapshot(&bytes).expect("decode"),
        snap,
        "case=roundtrip"
    );
}

#[test]
fn snapshot_colors_shapes_and_fields_have_golden_bytes() {
    let styled = run(
        "A",
        Color::Palette(7),
        Color::Rgb { r: 1, g: 2, b: 3 },
        ATTR_BOLD | ATTR_UNDERLINE,
    );
    let cur = Cursor::new(0, 1, false, CursorShape::Bar, true);
    let snap = snapshot(2, vec![row(vec![styled])], cur);
    let bytes = encode_snapshot(&snap);
    assert_eq!(
        bytes,
        [2, 1, 1, 1, 1, 65, 1, 7, 2, 1, 2, 3, 9, 0, 1, 0, 3, 1],
        "case=styled"
    );
    assert_eq!(
        decode_snapshot(&bytes).expect("decode"),
        snap,
        "case=roundtrip"
    );
}

#[test]
fn patch_op_tags_and_field_order_have_golden_bytes() {
    let write = patch(vec![write(1, 2, 3, vec![plain("abc")])]);
    assert_eq!(
        encode_patch(&write),
        [1, 0, 1, 2, 3, 1, 3, 97, 98, 99, 0, 0, 0],
        "case=write"
    );
    let erase = patch(vec![erase(1, 2, 3)]);
    assert_eq!(encode_patch(&erase), [1, 1, 1, 2, 3], "case=erase");
    let up = patch(vec![scroll_up(0, 2, 1)]);
    assert_eq!(encode_patch(&up), [1, 2, 0, 2, 1], "case=scroll_up");
    let down = patch(vec![scroll_down(0, 2, 1)]);
    assert_eq!(encode_patch(&down), [1, 3, 0, 2, 1], "case=scroll_down");
    let clear = patch(vec![GridOp::Clear]);
    assert_eq!(encode_patch(&clear), [1, 4], "case=clear");
    let set_cursor = patch(vec![GridOp::SetCursor(Cursor::new(
        0,
        1,
        true,
        CursorShape::Underline,
        false,
    ))]);
    assert_eq!(
        encode_patch(&set_cursor),
        [1, 5, 0, 1, 1, 2, 0],
        "case=set_cursor"
    );
    let minimal = snapshot(
        1,
        vec![Row::blank()],
        Cursor::new(0, 0, true, CursorShape::Default, false),
    );
    let replace = patch(vec![GridOp::Replace(minimal)]);
    assert_eq!(
        encode_patch(&replace),
        [1, 6, 1, 1, 1, 0, 0, 0, 1, 0, 0],
        "case=replace"
    );
}

#[test]
fn canonical_snapshot_and_patch_roundtrip() {
    let snap = snapshot(
        4,
        vec![row(vec![run(
            "A界",
            Color::Palette(3),
            Color::Rgb { r: 9, g: 8, b: 7 },
            ATTR_INVERSE | ATTR_ITALIC,
        )])],
        Cursor::new(0, 3, true, CursorShape::Block, true),
    );
    let bytes = encode_snapshot(&snap);
    assert_eq!(decode_snapshot(&bytes).expect("roundtrip"), snap);

    let ops = vec![
        write(0, 1, 2, vec![plain("x ")]),
        erase(0, 0, 1),
        GridOp::SetCursor(Cursor::new(0, 0, false, CursorShape::Bar, true)),
    ];
    let patch = patch(ops);
    let bytes = encode_patch(&patch);
    assert_eq!(decode_patch(&bytes).expect("roundtrip"), patch);
}

// --- strict decode and validation errors ---

#[test]
fn snapshot_decode_rejects_noncanonical_and_malformed_bytes() {
    let golden = [1_u8, 1, 1, 0, 0, 0, 1, 0, 0];
    let trailing = [golden.as_slice(), &[0]].concat();
    assert_eq!(
        decode_snapshot(&trailing),
        Err(GridError::Decode),
        "case=trailing"
    );
    assert_eq!(
        decode_snapshot(&golden[..8]),
        Err(GridError::Decode),
        "case=truncated"
    );
    let non_minimal = [0x81_u8, 0x00, 1, 1, 0, 0, 0, 1, 0, 0];
    assert_eq!(
        decode_snapshot(&non_minimal),
        Err(GridError::Decode),
        "case=non_minimal_varint"
    );
    let unknown_color_tag = [1_u8, 1, 1, 1, 1, 65, 3, 0, 0, 0, 0, 0, 1, 0, 0];
    assert!(
        decode_snapshot(&unknown_color_tag).is_err(),
        "case=unknown_color_tag"
    );
    let mut bad_shape = [2_u8, 1, 1, 1, 1, 65, 1, 7, 2, 1, 2, 3, 9, 0, 1, 0, 3, 1];
    bad_shape[16] = 4;
    assert!(
        decode_snapshot(&bad_shape).is_err(),
        "case=unknown_shape_tag"
    );
    let mut bad_bool = golden;
    bad_bool[6] = 2;
    assert!(decode_snapshot(&bad_bool).is_err(), "case=bad_bool");
    let bad_utf8 = [1_u8, 1, 1, 1, 1, 0xFF, 0, 0, 0, 0, 0, 1, 0, 0];
    assert_eq!(
        decode_snapshot(&bad_utf8),
        Err(GridError::Decode),
        "case=bad_utf8"
    );
    let mut reserved_attrs = [1_u8, 1, 1, 1, 1, 65, 1, 7, 2, 1, 2, 3, 9, 0, 1, 0, 3, 1];
    reserved_attrs[12] = 0x20;
    assert_eq!(
        decode_snapshot(&reserved_attrs),
        Err(GridError::ReservedAttrs),
        "case=reserved_attrs"
    );
    let mut control_text = [1_u8, 1, 1, 1, 1, 65, 0, 0, 0, 0, 0, 1, 0, 0];
    control_text[5] = 0x01;
    assert_eq!(
        decode_snapshot(&control_text),
        Err(GridError::InvalidCell),
        "case=control_text"
    );
    let oversized = vec![0_u8; MAX_GRID_SNAPSHOT_BYTES + 1];
    assert_eq!(
        decode_snapshot(&oversized),
        Err(GridError::Bound {
            what: "snapshot_bytes"
        }),
        "case=oversized"
    );
}

#[test]
fn patch_decode_rejects_unknown_tags_trailing_and_invalid_ops() {
    assert_eq!(
        decode_patch(&[1, 4, 0]),
        Err(GridError::Decode),
        "case=trailing"
    );
    assert_eq!(
        decode_patch(&[1, 7]),
        Err(GridError::Decode),
        "case=unknown_tag"
    );
    assert_eq!(
        decode_patch(&[1, 4][..1]),
        Err(GridError::Decode),
        "case=truncated"
    );
    let non_minimal = [0x81_u8, 0x00, 4];
    assert_eq!(
        decode_patch(&non_minimal),
        Err(GridError::Decode),
        "case=non_minimal_varint"
    );
    let zero_len_write = [1_u8, 0, 0, 0, 0, 0];
    assert_eq!(
        decode_patch(&zero_len_write),
        Err(GridError::InvalidOp),
        "case=zero_len"
    );
    let bad_coverage = [1_u8, 0, 0, 0, 3, 1, 2, 97, 98, 0, 0, 0];
    assert_eq!(
        decode_patch(&bad_coverage),
        Err(GridError::RunCoverage),
        "case=coverage"
    );
    let minimal = [1_u8, 1, 1, 0, 0, 0, 1, 0, 0];
    let mut replace_not_alone = vec![2, 4, 6];
    replace_not_alone.extend_from_slice(&minimal);
    assert_eq!(
        decode_patch(&replace_not_alone),
        Err(GridError::ReplaceNotAlone),
        "case=replace_not_alone"
    );
    let mut reserved = [1_u8, 0, 0, 0, 1, 1, 1, 97, 0, 0, 0];
    reserved[10] = 0x20;
    assert_eq!(
        decode_patch(&reserved),
        Err(GridError::ReservedAttrs),
        "case=reserved_attrs"
    );
    let too_big = vec![0_u8; MAX_GRID_PATCH_BYTES + 1];
    assert_eq!(
        decode_patch(&too_big),
        Err(GridError::Bound {
            what: "patch_bytes"
        }),
        "case=oversized"
    );
}

#[test]
fn size_snapshot_validation_table() {
    let cases = [
        (Size::try_new(0, 1), GridError::InvalidSize, "cols_zero"),
        (Size::try_new(257, 1), GridError::InvalidSize, "cols_max"),
        (Size::try_new(1, 0), GridError::InvalidSize, "rows_zero"),
        (Size::try_new(1, 97), GridError::InvalidSize, "rows_max"),
    ];
    for (got, want, name) in cases {
        assert_eq!(got, Err(want), "case={name}");
    }
    assert!(
        Size::try_new(MAX_GRID_COLS, MAX_GRID_ROWS).is_ok(),
        "case=max_ok"
    );
    let size1 = Size::try_new(1, 1).expect("size");
    assert_eq!(
        Snapshot::try_new(size1, Vec::new(), cursor(0, 0)),
        Err(GridError::RowCount),
        "case=row_count"
    );
    assert_eq!(
        Snapshot::try_new(size1, vec![row(vec![plain("ab")])], cursor(0, 0)),
        Err(GridError::RowWidth),
        "case=row_width"
    );
    assert_eq!(
        Snapshot::try_new(size1, vec![Row::blank()], cursor(1, 0)),
        Err(GridError::CursorOutOfRange),
        "case=cursor_row"
    );
    assert_eq!(
        Snapshot::try_new(size1, vec![Row::blank()], cursor(0, 1)),
        Err(GridError::CursorOutOfRange),
        "case=cursor_col"
    );
}

#[test]
fn run_row_validation_table() {
    assert_eq!(
        Run::try_new("", Color::Default, Color::Default, 0),
        Err(GridError::EmptyRun),
        "case=empty_run"
    );
    assert_eq!(
        Run::try_new("a", Color::Default, Color::Default, ATTR_RESERVED_MASK),
        Err(GridError::ReservedAttrs),
        "case=reserved_attrs"
    );
    assert_eq!(
        Row::try_new(vec![plain("a"), plain("b")]),
        Err(GridError::RunStyleSplit),
        "case=style_split"
    );
    assert_eq!(
        Row::try_new(vec![plain(" ")]),
        Err(GridError::TrailingBlank),
        "case=trailing_blank"
    );
    assert_eq!(
        Run::try_new("a\n", Color::Default, Color::Default, 0),
        Err(GridError::InvalidCell),
        "case=control_newline"
    );
    assert_eq!(
        Run::try_new("\u{0001}", Color::Default, Color::Default, 0),
        Err(GridError::InvalidCell),
        "case=control_c0"
    );
    assert_eq!(
        Run::try_new("\u{007F}", Color::Default, Color::Default, 0),
        Err(GridError::InvalidCell),
        "case=control_del"
    );
    assert_eq!(
        Run::try_new("\u{0301}", Color::Default, Color::Default, 0),
        Err(GridError::InvalidCell),
        "case=isolated_zero_width"
    );
    assert_eq!(
        Run::try_new("\u{0301}a", Color::Default, Color::Default, 0),
        Err(GridError::InvalidCell),
        "case=discarded_zero_width"
    );
    assert_eq!(
        lattice_view_tree::cells("\u{0301}a")
            .expect("view-tree discards isolated scalar")
            .len(),
        1,
        "case=view_tree_discards"
    );
    let too_long = format!("e{}", "\u{0301}".repeat(16));
    assert!(too_long.len() > MAX_CELL_BYTES, "case=fixture_length");
    assert_eq!(
        Run::try_new(too_long, Color::Default, Color::Default, 0),
        Err(GridError::InvalidCell),
        "case=cell_bytes"
    );
}

#[test]
fn op_and_patch_validation_table() {
    assert_eq!(
        WriteOp::try_new(0, 0, 0, vec![plain("a")]),
        Err(GridError::InvalidOp),
        "case=write_zero_len"
    );
    assert_eq!(
        WriteOp::try_new(0, 0, 2, vec![plain("a")]),
        Err(GridError::RunCoverage),
        "case=write_coverage"
    );
    assert_eq!(
        EraseOp::try_new(0, 0, 0),
        Err(GridError::InvalidOp),
        "case=erase_zero_len"
    );

    assert_eq!(
        ScrollOp::try_new(2, 1, 1),
        Err(GridError::InvalidOp),
        "case=scroll_inverted"
    );
    assert_eq!(
        ScrollOp::try_new(0, 1, 0),
        Err(GridError::InvalidOp),
        "case=scroll_zero_n"
    );
    assert_eq!(
        GridPatch::try_new(Vec::new()),
        Err(GridError::EmptyPatch),
        "case=empty_patch"
    );
    let clear_ops = (0..=MAX_GRID_PATCH_OPS).map(|_| GridOp::Clear).collect();
    assert_eq!(
        GridPatch::try_new(clear_ops),
        Err(GridError::TooManyOps),
        "case=too_many_ops"
    );
    assert_eq!(
        GridPatch::try_new(vec![GridOp::Clear, GridOp::Clear]),
        Ok(patch_clear(2)),
        "case=two_clears"
    );
}

fn patch_clear(count: usize) -> GridPatch {
    GridPatch::try_new((0..count).map(|_| GridOp::Clear).collect()).expect("valid clears")
}

#[test]
fn cell_model_grapheme_wide_and_zero_width_cases() {
    let cases = [
        ("e\u{0301}", 1, "combining_attaches"),
        ("界", 2, "cjk_wide"),
        ("Ａ", 2, "fullwidth"),
        ("😀", 2, "emoji_presentation"),
        ("👨‍👩‍👧", 2, "zwj_emoji"),
        ("🇺🇸", 2, "flag"),
        ("가", 2, "hangul_wide"),
        ("\u{0915}\u{094D}\u{0937}", 1, "indic_conjunct"),
        ("a\u{200B}", 1, "format_control_attaches"),
        ("a\u{FE0F}", 1, "variation_selector_attaches"),
    ];
    for (cluster, width, name) in cases {
        let test_run = run(cluster, Color::Default, Color::Default, 0);
        let snap = snapshot(width, vec![row(vec![test_run])], cursor(0, 0));
        assert_eq!(snap.rows()[0].runs()[0].text(), cluster, "case={name}");
        if width == 1 {
            assert_eq!(
                Snapshot::try_new(
                    Size::try_new(1, 1).expect("size"),
                    vec![row(vec![run(cluster, Color::Default, Color::Default, 0)])],
                    cursor(0, 0),
                )
                .map(|_| ()),
                Ok(()),
                "case={name}_fits_one"
            );
        } else {
            assert_eq!(
                Snapshot::try_new(
                    Size::try_new(1, 1).expect("size"),
                    vec![row(vec![run(cluster, Color::Default, Color::Default, 0)])],
                    cursor(0, 0),
                ),
                Err(GridError::RowWidth),
                "case={name}_needs_two"
            );
        }
    }
    let wide = run("界", Color::Default, Color::Default, 0);
    let snap = snapshot(2, vec![row(vec![wide])], cursor(0, 1));
    assert_eq!(snap.cursor().col(), 1, "cursor_on_continuation_allowed");
    let styled_space = run(" ", Color::Palette(1), Color::Default, 0);
    assert!(
        Row::try_new(vec![styled_space]).is_ok(),
        "case=styled_space"
    );
}

// --- apply semantics ---

#[test]
fn write_and_erase_spans_and_trailing_blanks() {
    let old = blank_snapshot(4, 1);
    let p = patch(vec![write(0, 0, 2, vec![plain("a ")])]);
    let new = apply_patch(&old, &p).expect("apply");
    assert_eq!(
        row_texts(&new, 0),
        vec!["a".to_owned()],
        "case=trailing_trim"
    );
    let old_text = snapshot(4, vec![row(vec![plain("abcd")])], cursor(0, 0));
    let p = patch(vec![write(0, 0, 4, vec![plain("x   ")])]);
    let new = apply_patch(&old_text, &p).expect("apply");
    assert_eq!(new.rows()[0].runs()[0].text(), "x", "case=canonical_row");
    let p = patch(vec![erase(0, 0, 4)]);
    let new = apply_patch(&old_text, &p).expect("apply");
    assert_eq!(new, blank_snapshot(4, 1), "case=erase_all");
}

#[test]
fn wide_glyph_half_cleanup_on_write_and_erase() {
    let wide = run("界", Color::Default, Color::Default, 0);
    let base = snapshot(2, vec![row(vec![wide.clone()])], cursor(0, 0));
    let cases = [
        (
            patch(vec![write(0, 1, 1, vec![plain("x")])]),
            vec![" x"],
            "write_continuation",
        ),
        (
            patch(vec![write(0, 0, 1, vec![plain("x")])]),
            vec!["x"],
            "write_lead",
        ),
        (
            patch(vec![erase(0, 1, 1)]),
            Vec::<&str>::new(),
            "erase_continuation",
        ),
        (
            patch(vec![erase(0, 0, 1)]),
            Vec::<&str>::new(),
            "erase_lead",
        ),
    ];
    for (p, want, name) in cases {
        let new = apply_patch(&base, &p).expect("apply");
        assert_eq!(row_texts(&new, 0), want, "case={name}");
        let bytes = encode_snapshot(&new);
        assert_eq!(
            decode_snapshot(&bytes).expect("canonical"),
            new,
            "case={name}_canonical"
        );
    }
    let base2 = snapshot(3, vec![row(vec![plain("a界")])], cursor(0, 0));
    let p = patch(vec![write(0, 1, 2, vec![plain("xy")])]);
    let new = apply_patch(&base2, &p).expect("apply");
    assert_eq!(
        row_texts(&new, 0),
        vec!["axy".to_owned()],
        "case=write_whole_wide"
    );
}

#[test]
fn scroll_ops_follow_temporary_grid_semantics() {
    let rows = vec![
        row(vec![plain("A")]),
        row(vec![plain("B")]),
        row(vec![plain("C")]),
        row(vec![plain("D")]),
    ];
    let base = snapshot(1, rows, cursor(0, 0));
    let cases = [
        (scroll_up(0, 3, 1), vec!["B", "C", "D", ""], "up_1"),
        (scroll_up(0, 3, 2), vec!["C", "D", "", ""], "up_2"),
        (scroll_up(0, 3, 4), vec!["", "", "", ""], "up_height"),
        (scroll_up(0, 3, 9), vec!["", "", "", ""], "up_over_height"),
        (scroll_up(1, 2, 1), vec!["A", "C", "", "D"], "up_region"),
        (scroll_down(0, 3, 1), vec!["", "A", "B", "C"], "down_1"),
        (scroll_down(0, 3, 2), vec!["", "", "A", "B"], "down_2"),
        (scroll_down(0, 3, 4), vec!["", "", "", ""], "down_height"),
        (scroll_down(1, 2, 1), vec!["A", "", "B", "D"], "down_region"),
    ];
    for (op, want, name) in cases {
        let new = apply_patch(&base, &patch(vec![op])).expect("apply");
        let got: Vec<String> = (0..4)
            .map(|r| {
                new.rows()[r]
                    .runs()
                    .first()
                    .map_or(String::new(), |run| run.text().to_owned())
            })
            .collect();
        assert_eq!(got, want, "case={name}");
    }
}

#[test]
fn clear_and_cursor_semantics() {
    let styled = run("A", Color::Palette(2), Color::Default, ATTR_BOLD);
    let base = snapshot(
        2,
        vec![row(vec![styled])],
        Cursor::new(0, 1, true, CursorShape::Bar, true),
    );
    let p = patch(vec![GridOp::Clear]);
    let new = apply_patch(&base, &p).expect("apply");
    assert_eq!(new.rows()[0], Row::blank(), "case=clear_cells");
    assert_eq!(new.size(), base.size(), "case=clear_size");
    assert_eq!(new.cursor(), base.cursor(), "case=clear_cursor");
    let p = patch(vec![write(0, 0, 1, vec![plain("x")])]);
    let new = apply_patch(&base, &p).expect("apply");
    assert_eq!(new.cursor(), base.cursor(), "case=write_cursor");
    let target = Cursor::new(0, 1, false, CursorShape::Underline, true);
    let p = patch(vec![GridOp::SetCursor(target)]);
    let new = apply_patch(&base, &p).expect("apply");
    assert_eq!(new.cursor(), target, "case=set_cursor");
    let bad = patch(vec![GridOp::SetCursor(Cursor::new(
        0,
        2,
        true,
        CursorShape::Block,
        false,
    ))]);
    assert_eq!(
        apply_patch(&base, &bad),
        Err(GridError::CursorOutOfRange),
        "case=bad_cursor"
    );
}

#[test]
fn replace_is_sole_op_and_applies_snapshot() {
    let old = blank_snapshot(2, 1);
    let new_snap = snapshot(3, vec![row(vec![plain("abc")])], cursor(0, 2));
    let p = patch(vec![GridOp::Replace(new_snap.clone())]);
    assert_eq!(
        apply_patch(&old, &p).expect("apply"),
        new_snap,
        "case=replace"
    );
    assert_eq!(
        apply_patch_bytes(&encode_snapshot(&old), &encode_patch(&p)).expect("bytes"),
        encode_snapshot(&new_snap),
        "case=bytes"
    );
    assert_eq!(
        GridPatch::try_new(vec![GridOp::Replace(new_snap.clone()), GridOp::Clear]),
        Err(GridError::ReplaceNotAlone),
        "case=replace_not_alone"
    );
}

#[test]
fn apply_is_atomic_and_rejects_out_of_range_ops() {
    let old = snapshot(2, vec![row(vec![plain("ab")])], cursor(0, 0));
    let old_bytes = encode_snapshot(&old);
    let valid = write(0, 0, 1, vec![plain("x")]);
    let invalid_ops = [
        (write(1, 0, 1, vec![plain("x")]), "row_out_of_range"),
        (write(0, 2, 1, vec![plain("x")]), "col_out_of_range"),
        (write(0, 1, 2, vec![plain("xy")]), "span_out_of_range"),
        (erase(0, 2, 1), "erase_col_out_of_range"),
        (scroll_up(0, 1, 1), "scroll_bottom_out_of_range"),
    ];
    for (bad_op, name) in invalid_ops {
        let p = patch(vec![valid.clone(), bad_op]);
        assert_eq!(
            apply_patch(&old, &p),
            Err(GridError::OpOutOfRange),
            "case={name}"
        );
        let patch_bytes = encode_patch(&p);
        assert_eq!(
            apply_patch_bytes(&old_bytes, &patch_bytes),
            Err(GridError::OpOutOfRange),
            "case={name}_bytes"
        );
    }
    assert_eq!(
        apply_patch(&old, &patch(vec![GridOp::Clear]))
            .expect("old readable")
            .size(),
        old.size(),
        "case=old_untouched"
    );
    let corrupt_state = [0_u8; 3];
    let p = patch(vec![GridOp::Clear]);
    assert!(
        apply_patch_bytes(&corrupt_state, &encode_patch(&p)).is_err(),
        "case=bad_state"
    );
}

// --- domain type ---

#[test]
fn domain_type_contract_and_registration() {
    assert_eq!(GRID_SCREEN_TYPE_NAME, "dev.lattice.terminal.grid_screen");
    assert_eq!(GRID_SCREEN_VERSION, 1);
    let domain = grid_screen_domain();
    assert_eq!(domain.type_name(), GRID_SCREEN_TYPE_NAME);
    assert_eq!(domain.version(), GRID_SCREEN_VERSION);
    let snap = snapshot(1, vec![row(vec![plain("a")])], cursor(0, 0));
    let bytes = encode_snapshot(&snap);
    assert!(domain.validate(&bytes), "case=validate_ok");
    assert!(!domain.validate(&[0]), "case=validate_bad");
    let p = patch(vec![GridOp::Clear]);
    let new_bytes = domain
        .apply_patch(&bytes, &encode_patch(&p))
        .expect("domain apply");
    assert_eq!(
        new_bytes,
        encode_snapshot(&blank_snapshot(1, 1)),
        "case=apply_bytes"
    );
    assert_eq!(domain.apply_patch(&bytes, &[0]), None, "case=bad_patch");
    let registry = grid_screen_registry();
    let node = Node::Domain(DomainNode {
        type_name: GRID_SCREEN_TYPE_NAME.to_owned(),
        version: GRID_SCREEN_VERSION,
        payload: bytes,
    });
    let encoded = encode_node(&node);
    assert_eq!(decode_node(&encoded, &registry).expect("registered"), node);
    assert_eq!(GridScreenDomain::new(), GridScreenDomain, "case=unit");
}

#[test]
fn error_codes_are_stable() {
    let cases = [
        (GridError::Decode, "grid.decode"),
        (GridError::Bound { what: "x" }, "grid.bound"),
        (GridError::InvalidSize, "grid.invalid_size"),
        (GridError::RowCount, "grid.row_count"),
        (GridError::RowWidth, "grid.row_width"),
        (GridError::EmptyRun, "grid.empty_run"),
        (GridError::RunStyleSplit, "grid.run_style_split"),
        (GridError::RunCoverage, "grid.run_coverage"),
        (GridError::TrailingBlank, "grid.trailing_blank"),
        (GridError::InvalidCell, "grid.invalid_cell"),
        (GridError::ReservedAttrs, "grid.reserved_attrs"),
        (GridError::CursorOutOfRange, "grid.cursor_out_of_range"),
        (GridError::EmptyPatch, "grid.empty_patch"),
        (GridError::TooManyOps, "grid.too_many_ops"),
        (GridError::ReplaceNotAlone, "grid.replace_not_alone"),
        (GridError::InvalidOp, "grid.invalid_op"),
        (GridError::OpOutOfRange, "grid.op_out_of_range"),
        (GridError::Unencodable, "grid.unencodable"),
    ];
    for (error, code) in cases {
        assert_eq!(error.code(), code, "case={code}");
    }
}

// --- constants and worst-case bounds ---

#[test]
fn spec_constants_are_exact() {
    assert_eq!(MAX_GRID_COLS, 256);
    assert_eq!(MAX_GRID_ROWS, 96);
    assert_eq!(MAX_GRID_SNAPSHOT_BYTES, 1_032_512);
    assert_eq!(MAX_GRID_PATCH_BYTES, 1_032_512);
    assert_eq!(MAX_GRID_PATCH_OPS, 1_024);
    assert_eq!(MAX_SYNC_UPDATE_HOLD.as_millis(), 100);
    assert_eq!(MAX_CELL_BYTES, 32);
    assert_eq!(
        ATTR_BOLD | ATTR_DIM | ATTR_ITALIC | ATTR_UNDERLINE | ATTR_INVERSE,
        0x1F
    );
    assert_eq!(ATTR_RESERVED_MASK, 0xE0);
}

#[test]
fn cell_model_matches_view_tree_unicode_15_1() {
    assert_eq!(
        lattice_view_tree::CELL_MODEL_UNICODE_VERSION,
        (15, 1, 0),
        "shared cell model pinned to Unicode 15.1"
    );
    let cases = [
        "a",
        "é",
        "e\u{0301}",
        "中",
        "😀",
        "👨‍👩‍👧",
        "🇺🇸",
        "가",
        "\u{0915}\u{094D}\u{0937}",
        "a\u{200B}",
        "a\u{FE0F}",
        "界好",
    ];
    for text in cases {
        cross_check_cells(text);
    }
}

fn cross_check_cells(text: &str) {
    let vt_cells = lattice_view_tree::cells(text).expect("valid view-tree cells");
    let vt_width = lattice_view_tree::monospace_width(text).expect("valid view-tree width");
    assert_eq!(
        vt_cells
            .iter()
            .map(|cell| usize::from(cell.width()))
            .sum::<usize>(),
        vt_width,
        "case=width_sum {text:?}"
    );
    for cell in &vt_cells {
        let width = u32::from(cell.width());
        let snap = snapshot(width, vec![row(vec![plain(cell.text())])], cursor(0, 0));
        assert_eq!(
            snap.rows()[0].runs()[0].text(),
            cell.text(),
            "case=cell {text:?}"
        );
    }
    let width = u32::try_from(vt_width).expect("width fits u32");
    assert!(width > 0, "case=nonempty {text:?}");
    let snap = snapshot(width, vec![row(vec![plain(text)])], cursor(0, 0));
    assert_eq!(snap.rows()[0].runs()[0].text(), text, "case=text {text:?}");
    assert_eq!(
        decode_snapshot(&encode_snapshot(&snap)).expect("roundtrip"),
        snap,
        "case=roundtrip {text:?}"
    );
    if width > 1 {
        assert_eq!(
            Snapshot::try_new(
                Size::try_new(width - 1, 1).expect("cols"),
                vec![row(vec![plain(text)])],
                cursor(0, 0),
            ),
            Err(GridError::RowWidth),
            "case=narrow {text:?}"
        );
    }
}

#[test]
fn worst_case_snapshot_and_replace_patch_fit_bounds() {
    let cell = format!("é{}", "\u{0301}".repeat(15));
    assert_eq!(cell.len(), MAX_CELL_BYTES, "case=cell_bytes");
    let runs: Vec<Run> = (0..=255_u8)
        .map(|index| {
            Run::try_new(
                cell.clone(),
                Color::Rgb {
                    r: index,
                    g: 1,
                    b: 2,
                },
                Color::Rgb { r: 3, g: 4, b: 5 },
                0,
            )
            .expect("worst-case run")
        })
        .collect();
    assert_eq!(runs.len(), 256, "case=run_count");
    let worst_row = Row::try_new(runs).expect("worst-case row");
    let rows = vec![worst_row; MAX_GRID_ROWS as usize];
    let size = Size::try_new(MAX_GRID_COLS, MAX_GRID_ROWS).expect("max size");
    let worst_cursor = Cursor::new(95, 255, true, CursorShape::Bar, true);
    let worst = Snapshot::try_new(size, rows, worst_cursor).expect("worst snapshot valid");
    let bytes = encode_snapshot(&worst);
    assert_eq!(bytes.len(), 1_032_394, "INV-GS-2 exact worst-case");
    assert!(bytes.len() <= MAX_GRID_SNAPSHOT_BYTES, "INV-GS-2 bound");
    assert_eq!(
        decode_snapshot(&bytes).expect("worst decode"),
        worst,
        "case=worst_roundtrip"
    );
    let replace = GridPatch::try_new(vec![GridOp::Replace(worst)]).expect("replace fits");
    let patch_bytes = encode_patch(&replace);
    assert_eq!(patch_bytes.len(), 1_032_396, "GSE-6 exact replace bytes");
    assert!(patch_bytes.len() <= MAX_GRID_PATCH_BYTES, "GSE-6 bound");
    assert_eq!(
        decode_patch(&patch_bytes).expect("worst patch decode"),
        replace,
        "case=replace_roundtrip"
    );
}

#[test]
fn patch_byte_bound_rejects_oversized_multi_op_patch() {
    let cell = format!("é{}", "\u{0301}".repeat(15));
    let runs: Vec<Run> = (0..=255_u8)
        .map(|index| {
            Run::try_new(
                cell.clone(),
                Color::Rgb {
                    r: index,
                    g: 1,
                    b: 2,
                },
                Color::Rgb { r: 3, g: 4, b: 5 },
                0,
            )
            .expect("worst-case run")
        })
        .collect();
    let write_op = write(0, 0, 256, runs);
    let ops = vec![write_op; 96];
    assert_eq!(
        GridPatch::try_new(ops),
        Err(GridError::Bound {
            what: "patch_bytes"
        }),
        "case=oversized_patch"
    );
}

// --- delta generation ---

#[test]
fn diff_equal_emits_no_delta() {
    let snap = blank_snapshot(3, 2);
    assert_eq!(diff_snapshots(&snap, &snap.clone()), None, "case=equal");
}

#[test]
fn diff_cursor_only_emits_set_cursor() {
    let old = blank_snapshot(3, 2);
    let new = snapshot(
        3,
        vec![Row::blank(), Row::blank()],
        Cursor::new(1, 2, false, CursorShape::Block, true),
    );
    let p = diff_snapshots(&old, &new).expect("changed");
    assert_eq!(p, patch(vec![GridOp::SetCursor(new.cursor())]), "case=ops");
    assert_eq!(apply_patch(&old, &p).expect("apply"), new);
    let replace = patch(vec![GridOp::Replace(new.clone())]);
    assert!(
        encode_patch(&p).len() < encode_patch(&replace).len(),
        "case=smaller"
    );
}

#[test]
fn diff_geometry_change_emits_replace() {
    let old = blank_snapshot(2, 1);
    let new = blank_snapshot(3, 1);
    let p = diff_snapshots(&old, &new).expect("changed");
    assert_eq!(p, patch(vec![GridOp::Replace(new.clone())]), "case=replace");
    assert_eq!(apply_patch(&old, &p).expect("apply"), new);
}

#[test]
fn diff_row_changes_coalesce_write_and_erase() {
    let old = snapshot(4, vec![row(vec![plain("aX")])], cursor(0, 0));
    let new = snapshot(4, vec![row(vec![plain("abcd")])], cursor(0, 0));
    let p = diff_snapshots(&old, &new).expect("changed");
    assert_eq!(
        p,
        patch(vec![write(0, 1, 3, vec![plain("bcd")])]),
        "case=write_span"
    );
    assert_eq!(apply_patch(&old, &p).expect("apply"), new);
    let erased_old = snapshot(4, vec![row(vec![plain("abcd")])], cursor(0, 0));
    let erased_new = snapshot(4, vec![row(vec![plain("a")])], cursor(0, 0));
    let p = diff_snapshots(&erased_old, &erased_new).expect("changed");
    assert_eq!(p, patch(vec![erase(0, 1, 3)]), "case=erase_span");
    assert_eq!(apply_patch(&erased_old, &p).expect("apply"), erased_new);
}

#[test]
fn diff_write_span_retains_trailing_blanks() {
    let old = snapshot(4, vec![row(vec![plain("abcd")])], cursor(0, 0));
    let new = snapshot(4, vec![row(vec![plain("x")])], cursor(0, 0));
    let p = diff_snapshots(&old, &new).expect("changed");
    assert_eq!(p.ops().len(), 1, "case=one_op");
    match &p.ops()[0] {
        GridOp::Write(op) => {
            assert_eq!(op.row(), 0, "case=row");
            assert_eq!(op.col(), 0, "case=col");
            assert_eq!(op.len(), 4, "case=len");
            assert_eq!(op.runs()[0].text(), "x   ", "case=trailing_blanks_kept");
        }
        other => panic!("expected write, got {other:?}"),
    }
    assert_eq!(apply_patch(&old, &p).expect("apply"), new);
}

#[test]
fn diff_wide_glyph_change_expands_span() {
    let old = snapshot(3, vec![row(vec![plain("a界")])], cursor(0, 0));
    let new = snapshot(3, vec![row(vec![plain("abc")])], cursor(0, 0));
    let p = diff_snapshots(&old, &new).expect("changed");
    assert_eq!(
        p,
        patch(vec![write(0, 1, 2, vec![plain("bc")])]),
        "case=wide_to_narrow"
    );
    assert_eq!(apply_patch(&old, &p).expect("apply"), new);
    let old_wide = snapshot(
        2,
        vec![row(vec![run("界", Color::Default, Color::Default, 0)])],
        cursor(0, 0),
    );
    let new_styled = snapshot(
        2,
        vec![row(vec![run("界", Color::Palette(1), Color::Default, 0)])],
        cursor(0, 0),
    );
    let p = diff_snapshots(&old_wide, &new_styled).expect("changed");
    assert_eq!(
        p,
        patch(vec![write(
            0,
            0,
            2,
            vec![run("界", Color::Palette(1), Color::Default, 0)]
        )]),
        "case=style_change_wide"
    );
    assert_eq!(apply_patch(&old_wide, &p).expect("apply"), new_styled);
}

fn numbered_rows(cols: u32, rows: u32, tag: char) -> Vec<Row> {
    (0..rows)
        .map(|row_index| {
            let text: String = (0..cols)
                .map(|col| {
                    let index = (row_index * cols + col) % 26;
                    char::from_u32(u32::from(b'a') + index).expect("ascii")
                })
                .collect();
            let mut line = format!("{tag}{row_index:02}{text}");
            line.truncate(cols as usize);
            row(vec![plain(&line)])
        })
        .collect()
}

#[test]
fn diff_uses_scroll_and_cost_is_proportional_to_revealed_cells() {
    let cols = 80;
    let rows = 24;
    let old_rows = numbered_rows(cols, rows, 'o');
    let mut new_rows = old_rows[1..].to_vec();
    new_rows.push(row(vec![plain("newbottomrow")]));
    let old = snapshot(cols, old_rows, cursor(0, 0));
    let new = snapshot(cols, new_rows, cursor(0, 0));
    let p = diff_snapshots(&old, &new).expect("changed");
    assert_eq!(apply_patch(&old, &p).expect("apply"), new, "oracle");
    assert!(
        matches!(p.ops()[0], GridOp::ScrollUp(_)),
        "case=starts_with_scroll"
    );
    let scroll = match &p.ops()[0] {
        GridOp::ScrollUp(op) => op,
        _ => unreachable!(),
    };
    assert_eq!(
        (scroll.top(), scroll.bottom(), scroll.n()),
        (0, 23, 1),
        "case=region"
    );
    assert!(p.ops().len() <= 3, "case=small op count");
    let written_cells: u32 = p
        .ops()
        .iter()
        .map(|op| match op {
            GridOp::Write(write) => write.len(),
            GridOp::Erase(erase) => erase.len(),
            _ => 0,
        })
        .sum();
    assert!(written_cells <= cols, "case=revealed_cells_only");
    let patch_len = encode_patch(&p).len();
    let replace_len = encode_patch(&patch(vec![GridOp::Replace(new.clone())])).len();
    assert!(patch_len < replace_len, "case=smaller_than_replace");

    let tall_old = snapshot(cols, numbered_rows(cols, 96, 'o'), cursor(0, 0));
    let mut tall_new_rows = numbered_rows(cols, 96, 'o');
    tall_new_rows.remove(0);
    tall_new_rows.push(row(vec![plain("newbottomrow")]));
    let tall_new = snapshot(cols, tall_new_rows, cursor(0, 0));
    let tall_patch = diff_snapshots(&tall_old, &tall_new).expect("changed");
    assert_eq!(
        apply_patch(&tall_old, &tall_patch).expect("apply"),
        tall_new
    );
    assert!(
        matches!(tall_patch.ops()[0], GridOp::ScrollUp(_)),
        "case=tall_scroll"
    );
    assert!(
        encode_patch(&tall_patch).len() <= patch_len + 2,
        "case=scroll_cost_independent_of_rows {} {}",
        encode_patch(&tall_patch).len(),
        patch_len
    );
}

#[test]
fn diff_detects_scroll_subregion_and_down() {
    let rows = vec![
        row(vec![plain("A")]),
        row(vec![plain("B")]),
        row(vec![plain("C")]),
        row(vec![plain("D")]),
        row(vec![plain("E")]),
        row(vec![plain("F")]),
    ];
    let old = snapshot(1, rows, cursor(0, 0));
    let shifted = vec![
        row(vec![plain("A")]),
        row(vec![plain("B")]),
        row(vec![plain("D")]),
        row(vec![plain("E")]),
        Row::blank(),
        row(vec![plain("F")]),
    ];
    let new = snapshot(1, shifted, cursor(0, 0));
    let p = diff_snapshots(&old, &new).expect("changed");
    assert_eq!(p, patch(vec![scroll_up(2, 4, 1)]), "case=region_up");
    assert_eq!(apply_patch(&old, &p).expect("apply"), new);
    let down_base = snapshot(
        1,
        vec![
            row(vec![plain("A")]),
            row(vec![plain("B")]),
            row(vec![plain("C")]),
        ],
        cursor(0, 0),
    );
    let down_new = snapshot(
        1,
        vec![Row::blank(), row(vec![plain("A")]), row(vec![plain("B")])],
        cursor(0, 0),
    );
    let p = diff_snapshots(&down_base, &down_new).expect("changed");
    assert_eq!(p, patch(vec![scroll_down(0, 2, 1)]), "case=down");
    assert_eq!(apply_patch(&down_base, &p).expect("apply"), down_new);
}

#[test]
fn diff_falls_back_to_replace_when_ops_exceed_limit() {
    let cols = 255_u32;
    let text: String = (0..cols)
        .map(|col| if col % 2 == 0 { 'a' } else { ' ' })
        .collect();
    let rows = 9_u32;
    let old = blank_snapshot(cols, rows);
    let new_rows = (0..rows).map(|_| row(vec![plain(&text)])).collect();
    let new = snapshot(cols, new_rows, cursor(0, 0));
    let p = diff_snapshots(&old, &new).expect("changed");
    assert_eq!(
        p,
        patch(vec![GridOp::Replace(new.clone())]),
        "case=replace_fallback"
    );
    assert_eq!(apply_patch(&old, &p).expect("apply"), new);
}

#[test]
fn public_screen_accessors_are_observable() {
    let size = Size::try_new(2, 1).expect("size");
    assert_eq!((size.cols(), size.rows()), (2, 1), "case=size");
    let cur = Cursor::new(0, 1, true, CursorShape::Underline, true);
    assert_eq!(
        (
            cur.row(),
            cur.col(),
            cur.visible(),
            cur.shape(),
            cur.blink()
        ),
        (0, 1, true, CursorShape::Underline, true),
        "case=cursor"
    );
    let styled = run(
        "a",
        Color::Palette(4),
        Color::Rgb { r: 1, g: 2, b: 3 },
        ATTR_ITALIC,
    );
    assert_eq!(
        (styled.text(), styled.fg(), styled.bg(), styled.attrs()),
        (
            "a",
            Color::Palette(4),
            Color::Rgb { r: 1, g: 2, b: 3 },
            ATTR_ITALIC
        ),
        "case=run"
    );
    let snap = snapshot(2, vec![row(vec![plain("ab")])], cur);
    assert_eq!(snap.size().cols(), 2, "case=snapshot_size");
}

#[test]
fn public_op_accessors_are_observable() {
    let cur = Cursor::new(0, 1, true, CursorShape::Underline, true);
    let styled = run(
        "a",
        Color::Palette(4),
        Color::Rgb { r: 1, g: 2, b: 3 },
        ATTR_ITALIC,
    );
    let write_op = WriteOp::try_new(0, 0, 1, vec![styled]).expect("write");
    assert_eq!(
        (
            write_op.row(),
            write_op.col(),
            write_op.len(),
            write_op.is_empty()
        ),
        (0, 0, 1, false),
        "case=write_op"
    );
    assert_eq!(write_op.runs().len(), 1, "case=write_runs");
    let erase_op = EraseOp::try_new(0, 1, 1).expect("erase");
    assert_eq!(
        (
            erase_op.row(),
            erase_op.col(),
            erase_op.len(),
            erase_op.is_empty()
        ),
        (0, 1, 1, false),
        "case=erase_op"
    );
    let scroll = ScrollOp::try_new(0, 0, 1).expect("scroll");
    assert_eq!(
        (scroll.top(), scroll.bottom(), scroll.n()),
        (0, 0, 1),
        "case=scroll"
    );
    let p = patch(vec![
        write(0, 0, 1, vec![plain("x")]),
        GridOp::Erase(erase_op),
        scroll_up(0, 0, 1),
        GridOp::SetCursor(cur),
    ]);
    assert_eq!(p.ops().len(), 4, "case=patch_ops");
}

fn run_width(text: &str) -> u32 {
    (1..=4)
        .find(|len| WriteOp::try_new(0, 0, *len, vec![plain(text)]).is_ok())
        .expect("single cluster has width 1 or 2")
}

fn push_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let mut byte = u8::try_from(value & 0x7F).expect("fits a byte");
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
}

#[test]
fn adjacent_resegmenting_cells_are_rejected_atomically() {
    let zwj = "👨\u{200d}";
    let woman = "👩";
    let w1 = run_width(zwj);
    let w2 = run_width(woman);
    let old = blank_snapshot(w1 + w2, 1);
    let old_bytes = encode_snapshot(&old);
    let p = patch(vec![
        write(0, 0, w1, vec![plain(zwj)]),
        write(0, w1, w2, vec![plain(woman)]),
    ]);
    assert_eq!(
        apply_patch(&old, &p),
        Err(GridError::Unencodable),
        "case=zwj_apply"
    );
    assert_eq!(
        apply_patch_bytes(&old_bytes, &encode_patch(&p)),
        Err(GridError::Unencodable),
        "case=zwj_bytes"
    );
    assert_eq!(encode_snapshot(&old), old_bytes, "case=zwj_atomic");
    let wu = run_width("🇺");
    let ws = run_width("🇸");
    let old_flags = blank_snapshot(wu + ws, 1);
    let flags = patch(vec![
        write(0, 0, wu, vec![plain("🇺")]),
        write(0, wu, ws, vec![plain("🇸")]),
    ]);
    assert_eq!(
        apply_patch(&old_flags, &flags),
        Err(GridError::Unencodable),
        "case=regional_indicators"
    );
}

#[test]
fn adjacent_same_style_wide_cells_that_resegment_cleanly_are_kept() {
    let old = blank_snapshot(4, 1);
    let p = patch(vec![
        write(0, 0, 2, vec![plain("界")]),
        write(0, 2, 2, vec![plain("好")]),
    ]);
    let new = apply_patch(&old, &p).expect("CJK clusters concatenate cleanly");
    assert_eq!(new.rows()[0].runs().len(), 1, "case=merged_run");
    assert_eq!(new.rows()[0].runs()[0].text(), "界好", "case=text");
    assert_eq!(
        decode_snapshot(&encode_snapshot(&new)).expect("roundtrip"),
        new
    );
}

#[test]
fn decode_rejects_oversized_sequence_prefixes() {
    let mut rows_100k = vec![1_u8, 1];
    push_varint(&mut rows_100k, 100_000);
    rows_100k.resize(rows_100k.len() + 100_000, 0);
    assert_eq!(
        decode_snapshot(&rows_100k),
        Err(GridError::Decode),
        "case=rows_100k"
    );

    let mut runs_300 = vec![1_u8, 1, 1];
    push_varint(&mut runs_300, 300);
    runs_300.resize(runs_300.len() + 300 * 4, 0);
    assert_eq!(
        decode_snapshot(&runs_300),
        Err(GridError::Decode),
        "case=runs_300"
    );

    let mut text_9000 = vec![1_u8, 1, 1, 1];
    push_varint(&mut text_9000, 9000);
    text_9000.resize(text_9000.len() + 9000, b'a');
    text_9000.extend([0, 0, 0, 0, 0, 1, 0, 0]);
    assert_eq!(
        decode_snapshot(&text_9000),
        Err(GridError::Decode),
        "case=text_9000"
    );

    let mut ops_1025 = Vec::new();
    push_varint(&mut ops_1025, 1025);
    ops_1025.resize(ops_1025.len() + 1025, 4);
    assert_eq!(
        decode_patch(&ops_1025),
        Err(GridError::Decode),
        "case=ops_1025"
    );

    let mut write_runs_300 = vec![1_u8, 0, 0, 0, 1];
    push_varint(&mut write_runs_300, 300);
    write_runs_300.resize(write_runs_300.len() + 300 * 4, 0);
    assert_eq!(
        decode_patch(&write_runs_300),
        Err(GridError::Decode),
        "case=write_runs_300"
    );

    let mut ops_huge = Vec::new();
    push_varint(&mut ops_huge, 1_000_000);
    assert_eq!(
        decode_patch(&ops_huge),
        Err(GridError::Decode),
        "case=ops_huge"
    );
}

#[test]
fn max_bound_patch_and_grid_decode_roundtrip() {
    let max_patch = patch_clear(MAX_GRID_PATCH_OPS);
    let bytes = encode_patch(&max_patch);
    assert_eq!(
        decode_patch(&bytes).expect("max ops decode"),
        max_patch,
        "case=max_ops"
    );
    let blank = blank_snapshot(MAX_GRID_COLS, MAX_GRID_ROWS);
    let blank_bytes = encode_snapshot(&blank);
    assert_eq!(
        decode_snapshot(&blank_bytes).expect("max grid decode"),
        blank,
        "case=max_grid"
    );
}

#[test]
fn scroll_region_preserves_wide_glyphs_and_diff_uses_scroll() {
    let rows = vec![
        row(vec![plain("界a")]),
        row(vec![plain("b好")]),
        row(vec![plain("c")]),
        row(vec![plain("d")]),
    ];
    let old = snapshot(4, rows, cursor(0, 0));
    let up = patch(vec![scroll_up(0, 3, 1)]);
    let shifted = apply_patch(&old, &up).expect("scroll up");
    assert_eq!(
        row_texts(&shifted, 0),
        vec!["b好".to_owned()],
        "case=up_row0"
    );
    assert_eq!(row_texts(&shifted, 1), vec!["c".to_owned()], "case=up_row1");
    assert_eq!(
        decode_snapshot(&encode_snapshot(&shifted)).expect("roundtrip"),
        shifted
    );
    let down = patch(vec![scroll_down(0, 3, 1)]);
    let shifted_down = apply_patch(&old, &down).expect("scroll down");
    assert_eq!(
        row_texts(&shifted_down, 1),
        vec!["界a".to_owned()],
        "case=down_row1"
    );
    let region = patch(vec![scroll_up(0, 1, 1)]);
    let shifted_region = apply_patch(&old, &region).expect("scroll region");
    assert_eq!(
        row_texts(&shifted_region, 0),
        vec!["b好".to_owned()],
        "case=region_row0"
    );
    assert_eq!(
        row_texts(&shifted_region, 2),
        vec!["c".to_owned()],
        "case=region_row2"
    );
    let new_rows = vec![
        row(vec![plain("b好")]),
        row(vec![plain("c")]),
        row(vec![plain("d")]),
        row(vec![plain("e")]),
    ];
    let new = snapshot(4, new_rows, cursor(0, 0));
    let diff = diff_snapshots(&old, &new).expect("changed");
    assert!(
        matches!(diff.ops()[0], GridOp::ScrollUp(_)),
        "case=diff_scroll"
    );
    assert_eq!(apply_patch(&old, &diff).expect("diff apply"), new);
    assert_eq!(
        decode_snapshot(&encode_snapshot(&new)).expect("roundtrip"),
        new
    );
}

#[test]
fn op_width_bounds_and_roundtrip() {
    let too_wide = "a".repeat(usize::try_from(MAX_GRID_COLS).expect("cols fits usize") + 1);
    assert_eq!(
        WriteOp::try_new(0, 0, MAX_GRID_COLS + 1, vec![plain(&too_wide)]),
        Err(GridError::InvalidOp),
        "case=write_too_wide"
    );
    assert_eq!(
        EraseOp::try_new(0, 0, MAX_GRID_COLS + 1),
        Err(GridError::InvalidOp),
        "case=erase_too_wide"
    );
    let max_runs: Vec<Run> = (0..MAX_GRID_COLS)
        .map(|index| {
            run(
                "a",
                Color::Palette(u8::try_from(index).expect("palette index fits u8")),
                Color::Default,
                0,
            )
        })
        .collect();
    let max_write =
        GridOp::Write(WriteOp::try_new(0, 0, MAX_GRID_COLS, max_runs).expect("max-width write op"));
    let max_patch = patch(vec![max_write]);
    assert_eq!(
        decode_patch(&encode_patch(&max_patch)).expect("max-width patch decodes"),
        max_patch,
        "case=max_width_roundtrip"
    );
}

#[test]
fn v2_patch_framing_roundtrip() {
    assert_eq!(GRID_SCREEN_V2_VERSION, 2);
    let domain = grid_screen_domain_v2();
    assert_eq!(domain.version(), 2);
    assert_eq!(GridScreenDomainV2::new(), domain);

    let prev_small = blank_snapshot(10, 4);
    let next_small = snapshot(
        10,
        vec![
            row(vec![plain("a")]),
            Row::blank(),
            Row::blank(),
            Row::blank(),
        ],
        cursor(0, 1),
    );
    let prev_small_bytes = encode_snapshot(&prev_small);
    let tiny_patch = diff_snapshots(&prev_small, &next_small).expect("diff");
    let framed_tiny = encode_patch_v2(&prev_small_bytes, &tiny_patch);
    assert_eq!(framed_tiny[0], 0x00, "case=tiny_raw_tag");
    assert_eq!(
        apply_patch_v2_bytes(&prev_small_bytes, &framed_tiny).expect("apply tiny"),
        encode_snapshot(&next_small)
    );

    let prev_rows: Vec<Row> = (0..24)
        .map(|i| {
            row(vec![plain(&format!(
                "line {i:02}: repeated coding agent output context"
            ))])
        })
        .collect();
    let prev_big = snapshot(80, prev_rows, cursor(0, 0));
    let next_rows: Vec<Row> = (0..24)
        .map(|r| {
            row(vec![plain(&format!(
                "line {r:02}: updated coding agent output context"
            ))])
        })
        .collect();
    let next_big = snapshot(80, next_rows, cursor(23, 5));
    let prev_big_bytes = encode_snapshot(&prev_big);
    let big_patch = diff_snapshots(&prev_big, &next_big).expect("big diff");
    let raw_big = encode_patch(&big_patch);
    let framed_big = encode_patch_v2(&prev_big_bytes, &big_patch);
    assert_eq!(framed_big[0], 0x01, "case=big_compressed_tag");
    assert!(framed_big.len() <= raw_big.len(), "case=strictly_smaller");
    assert_eq!(
        domain
            .apply_patch(&prev_big_bytes, &framed_big)
            .expect("v2 domain apply"),
        encode_snapshot(&next_big)
    );
}

#[test]
fn v2_patch_framing_rejections() {
    let prev_small = blank_snapshot(10, 4);
    let next_small = snapshot(
        10,
        vec![
            row(vec![plain("a")]),
            Row::blank(),
            Row::blank(),
            Row::blank(),
        ],
        cursor(0, 1),
    );
    let prev_small_bytes = encode_snapshot(&prev_small);
    let tiny_patch = diff_snapshots(&prev_small, &next_small).expect("diff");
    let raw_tiny = encode_patch(&tiny_patch);

    assert_eq!(
        decode_patch_v2(&prev_small_bytes, &[]),
        Err(GridError::Decode)
    );
    assert_eq!(
        decode_patch_v2(&prev_small_bytes, &[0x02, 0x00]),
        Err(GridError::Decode)
    );

    let mut comp = Compress::new(Compression::new(6), true);
    comp.set_dictionary(&prev_small_bytes).expect("dict");
    let mut non_minimal = Vec::with_capacity(64);
    non_minimal.push(0x01);
    comp.compress_vec(&raw_tiny, &mut non_minimal, FlushCompress::Finish)
        .expect("compress");
    assert!(non_minimal.len() > raw_tiny.len());
    assert_eq!(
        decode_patch_v2(&prev_small_bytes, &non_minimal),
        Err(GridError::Decode)
    );
}

#[test]
fn v2_patch_framing_rejects_trailing_plain_and_zip_bomb() {
    let prev_rows: Vec<Row> = (0..24)
        .map(|i| {
            row(vec![plain(&format!(
                "line {i:02}: repeated coding agent output context"
            ))])
        })
        .collect();
    let prev_big = snapshot(80, prev_rows, cursor(0, 0));
    let next_rows: Vec<Row> = (0..24)
        .map(|r| {
            row(vec![plain(&format!(
                "line {r:02}: updated coding agent output context"
            ))])
        })
        .collect();
    let next_big = snapshot(80, next_rows, cursor(23, 5));
    let prev_big_bytes = encode_snapshot(&prev_big);
    let big_patch = diff_snapshots(&prev_big, &next_big).expect("big diff");
    let raw_big = encode_patch(&big_patch);

    let mut trailing = encode_patch_v2(&prev_big_bytes, &big_patch);
    trailing.push(0x00);
    assert_eq!(
        decode_patch_v2(&prev_big_bytes, &trailing),
        Err(GridError::Decode)
    );

    let mut plain_comp = Compress::new(Compression::new(6), true);
    let mut plain_zlib = Vec::with_capacity(raw_big.len() + 64);
    plain_zlib.push(0x01);
    plain_comp
        .compress_vec(&raw_big, &mut plain_zlib, FlushCompress::Finish)
        .expect("compress");
    assert_eq!(
        decode_patch_v2(&prev_big_bytes, &plain_zlib),
        Err(GridError::Decode)
    );

    let mut bomb_comp = Compress::new(Compression::new(6), true);
    bomb_comp.set_dictionary(&prev_big_bytes).expect("dict");
    let huge = vec![b'A'; MAX_GRID_PATCH_BYTES + 256];
    let mut bomb = Vec::with_capacity(8192);
    bomb.push(0x01);
    let mut pos = 0;
    loop {
        bomb.reserve(4096);
        let before = bomb_comp.total_in();
        let st = bomb_comp
            .compress_vec(&huge[pos..], &mut bomb, FlushCompress::Finish)
            .expect("compress bomb");
        pos += usize::try_from(bomb_comp.total_in() - before).expect("in");
        if st == Status::StreamEnd {
            break;
        }
    }
    assert_eq!(
        decode_patch_v2(&prev_big_bytes, &bomb),
        Err(GridError::Bound {
            what: "patch_bytes"
        })
    );
}
