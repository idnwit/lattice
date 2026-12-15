use lattice_view_tree::{
    CursorShape, Line, MAX_TERMINAL_COLS, MAX_TERMINAL_ROWS, Run, TerminalCursor, Tone,
};

use super::*;
use crate::tokens::{ANSI, color, typo};

fn run(text: &str, tone: Tone, bg: Option<Tone>, attrs: u8) -> Run {
    Run {
        text: text.to_owned(),
        tone,
        bg,
        attrs,
    }
}

fn line(runs: Vec<Run>) -> Line {
    Line { runs }
}

#[test]
fn terminal_cells_map_tones_backgrounds_and_attribute_bits() {
    let lines = vec![line(vec![
        run("ab", Tone::Term, None, 0b0001),
        run("cd", Tone::Ansi(2), Some(Tone::Base), 0b0010),
        run("e", Tone::Accent, Some(Tone::Ansi(5)), 0b0100),
        run("f", Tone::Rgb { r: 1, g: 2, b: 3 }, None, 0b1000),
    ])];
    let cursor = TerminalCursor {
        row: 0,
        col: 0,
        visible: true,
        shape: CursorShape::Block,
        blink: false,
    };
    let desc = describe_terminal(8, 1, &lines, &cursor, 13);
    assert_eq!(desc.font_size, 13);
    assert_eq!(desc.cell_w, 13.0 * 0.6);
    assert_eq!(desc.cell_h, typo::MONO_TERM.line);
    assert_eq!(desc.cells.len(), 6);
    let first = &desc.cells[0];
    assert_eq!(
        (first.row, first.col, first.width, first.text.as_str()),
        (0, 0, 1, "a")
    );
    assert_eq!(first.fg, color::FG_TERM);
    assert!(first.bg.is_none());
    assert_eq!(
        first.attrs,
        Attrs {
            bold: true,
            ..Attrs::default()
        }
    );
    let dim = &desc.cells[2];
    assert_eq!(dim.fg, ANSI[2]);
    assert_eq!(dim.bg, Some(color::BG_0));
    assert_eq!(
        dim.attrs,
        Attrs {
            dim: true,
            ..Attrs::default()
        }
    );
    let italic = &desc.cells[4];
    assert_eq!(italic.fg, color::ACCENT);
    assert_eq!(italic.bg, Some(ANSI[5]));
    assert!(italic.attrs.italic);
    let underline = &desc.cells[5];
    assert!(underline.attrs.underline);
    assert_eq!(
        underline.fg,
        gpui::Rgba {
            r: 1.0 / 255.0,
            g: 2.0 / 255.0,
            b: 3.0 / 255.0,
            a: 1.0
        }
    );
}

#[test]
fn wide_clusters_span_two_columns_without_a_continuation_cell() {
    let lines = vec![line(vec![run("界a", Tone::Term, None, 0)])];
    let cursor = TerminalCursor {
        row: 0,
        col: 0,
        visible: false,
        shape: CursorShape::Default,
        blink: false,
    };
    let desc = describe_terminal(4, 1, &lines, &cursor, 13);
    assert_eq!(desc.cells.len(), 2);
    assert_eq!(
        (
            desc.cells[0].col,
            desc.cells[0].width,
            desc.cells[0].text.as_str()
        ),
        (0, 2, "界")
    );
    assert_eq!(
        (
            desc.cells[1].col,
            desc.cells[1].width,
            desc.cells[1].text.as_str()
        ),
        (2, 1, "a")
    );
}

#[test]
fn cursor_shapes_visibility_blink_and_wide_cells_are_carried() {
    let lines = vec![line(vec![run("界x", Tone::Term, None, 0)])];
    let cases = [
        (CursorShape::Default, CursorShape::Block, 0, 2, Some("界")),
        (CursorShape::Block, CursorShape::Block, 0, 2, Some("界")),
        (CursorShape::Underline, CursorShape::Underline, 1, 1, None),
        (CursorShape::Block, CursorShape::Block, 1, 1, None),
        (CursorShape::Bar, CursorShape::Bar, 2, 1, Some("x")),
        (CursorShape::Block, CursorShape::Block, 3, 1, None),
    ];
    for (shape, resolved, col, width, text) in cases {
        let cursor = TerminalCursor {
            row: 0,
            col,
            visible: true,
            shape,
            blink: true,
        };
        let desc = describe_terminal(4, 1, &lines, &cursor, 13);
        assert_eq!(desc.cursor.shape, shape, "case={shape:?}");
        assert_eq!(
            desc.cursor.resolved_shape(),
            resolved,
            "case={shape:?} resolved"
        );
        assert_eq!(desc.cursor.width, width, "case={shape:?} width");
        assert_eq!(desc.cursor.text.as_deref(), text, "case={shape:?} text");
        assert!(desc.cursor.visible, "case={shape:?} visible");
        assert!(desc.cursor.blink, "case={shape:?} blink");
    }
}

#[test]
fn font_size_resolves_to_the_supported_range_with_default_13() {
    let cursor = TerminalCursor {
        row: 0,
        col: 0,
        visible: false,
        shape: CursorShape::Block,
        blink: false,
    };
    let desc =
        |font_size| describe_terminal(1, 1, &[line(Vec::new())], &cursor, font_size).font_size;
    for (input, want) in [(0, 13), (7, 13), (8, 8), (13, 13), (32, 32), (33, 13)] {
        assert_eq!(resolve_font_size(input), want, "case={input}");
        assert_eq!(desc(input), want, "describe case={input}");
    }
}

#[test]
fn cell_measurement_floors_remainders_and_clamps_to_grid_bounds() {
    let metrics = cell_metrics(13);
    assert_eq!(
        metrics,
        CellMetrics {
            cell_w: 7.8,
            cell_h: 20.0
        }
    );
    let cases = [
        ((780.0, 480.0), (100, 24)),
        ((7.0, 19.0), (1, 1)),
        ((800.0, 491.0), (102, 24)),
        (
            (100_000.0, 100_000.0),
            (MAX_TERMINAL_COLS, MAX_TERMINAL_ROWS),
        ),
    ];
    for ((w, h), want) in cases {
        assert_eq!(measure_terminal_cells(w, h, 13), want, "case={w}x{h}");
    }
}

#[test]
fn lines_expand_cells_and_track_widest_row() {
    let lines = vec![
        line(vec![run("ab", Tone::Term, None, 0b0001)]),
        line(Vec::new()),
        line(vec![run("界", Tone::Ansi(3), Some(Tone::Base), 0)]),
    ];
    let desc = describe_lines(&lines);
    assert_eq!((desc.cols, desc.rows), (2, 3));
    assert_eq!(desc.font_size, DEFAULT_TERMINAL_FONT_SIZE);
    assert_eq!(desc.cell_w, cell_metrics(13).cell_w);
    let positions: Vec<_> = desc
        .cells
        .iter()
        .map(|cell| (cell.row, cell.col, cell.width, cell.text.as_str()))
        .collect();
    assert_eq!(positions, [(0, 0, 1, "a"), (0, 1, 1, "b"), (2, 0, 2, "界")]);
}

#[test]
fn block_cursor_on_a_wide_continuation_cell_has_no_glyph() {
    let lines = vec![line(vec![run("界x", Tone::Term, None, 0)])];
    let cursor = TerminalCursor {
        row: 0,
        col: 1,
        visible: true,
        shape: CursorShape::Block,
        blink: false,
    };
    let desc = describe_terminal(4, 1, &lines, &cursor, 13);
    assert_eq!(desc.cursor.width, 1);
    assert!(desc.cursor.text.is_none());
}
