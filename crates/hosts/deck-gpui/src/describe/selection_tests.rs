use lattice_view_tree::{CellRange, CursorShape, Line, Run, TerminalCursor, Tone};

use super::*;
use crate::describe::terminal::describe_terminal;

fn run(text: &str, tone: Tone, bg: Option<Tone>, attrs: u8) -> Run {
    Run {
        text: text.to_owned(),
        tone,
        bg,
        attrs,
    }
}

fn terminal(lines: Vec<Line>) -> TerminalDesc {
    let cursor = TerminalCursor {
        row: 0,
        col: 0,
        visible: false,
        shape: CursorShape::Block,
        blink: false,
    };
    describe_terminal(8, 3, &lines, &cursor, 13)
}

fn range(start: (u32, u32), end: (u32, u32)) -> CellRange {
    CellRange {
        start_row: start.0,
        start_col: start.1,
        end_row: end.0,
        end_col: end.1,
    }
}

fn span(row: u32, col: u32, width: u32) -> SelectionSpan {
    SelectionSpan { row, col, width }
}

#[test]
fn vt_68_inner_rows_reach_the_grid_edge() {
    let cases = [
        ("one-row", range((1, 2), (1, 5)), vec![span(1, 2, 3)]),
        (
            "three-rows",
            range((0, 6), (2, 1)),
            vec![span(0, 6, 2), span(1, 0, 8), span(2, 0, 1)],
        ),
        (
            "ends-at-row-start",
            range((0, 7), (1, 0)),
            vec![span(0, 7, 1)],
        ),
    ];
    for (case, selection, want) in cases {
        let desc = with_viewport(terminal(Vec::new()), 0, Some(selection));
        let viewport = desc.viewport.expect("viewport");
        assert_eq!(viewport.selection, want, "case={case}");
    }
}

#[test]
fn vt_67_selected_cells_drop_their_background_and_keep_readable_tones() {
    let line = Line {
        runs: vec![
            run("a", Tone::Term, None, 0),
            run("b", Tone::Ansi(2), Some(Tone::Base), 0),
            run("c", Tone::Base, Some(Tone::Term), 0),
            run("d", Tone::Term, None, 0b0010),
            run("e", Tone::Base, Some(Tone::Term), 0),
        ],
    };
    let plain = terminal(vec![line.clone()]);
    let desc = with_viewport(terminal(vec![line]), 0, Some(range((0, 0), (0, 4))));
    let fg = |cell: usize| desc.cells[cell].fg;
    assert_eq!(fg(0), plain.cells[0].fg, "case=readable-tone-kept");
    assert_eq!(fg(1), plain.cells[1].fg, "case=green-kept");
    assert_eq!(fg(2), color::FG, "case=inverse-text-replaced");
    assert_eq!(fg(3), color::FG, "case=dim-replaced");
    assert!(!desc.cells[3].attrs.dim, "case=replaced-is-not-dimmed");
    assert!(
        desc.cells[..4].iter().all(|cell| cell.bg.is_none()),
        "case=fill-replaces-backgrounds"
    );
    assert_eq!(desc.cells[4], plain.cells[4], "case=outside-untouched");
}

#[test]
fn vt_75_every_selected_tone_meets_the_contrast_floor() {
    let tones = (0..16)
        .map(Tone::Ansi)
        .chain([Tone::Default, Tone::Muted, Tone::Term, Tone::Dim]);
    for tone in tones {
        for attrs in [0, 0b0010] {
            let line = Line {
                runs: vec![run("x", tone, None, attrs)],
            };
            let desc = with_viewport(terminal(vec![line]), 0, Some(range((0, 0), (0, 1))));
            let cell = &desc.cells[0];
            let alpha = if cell.attrs.dim {
                TERMINAL_DIM_ALPHA
            } else {
                1.0
            };
            let shown = blend(cell.fg, alpha, color::ACCENT_BORDER);
            assert!(
                contrast(shown, color::ACCENT_BORDER) >= MIN_CONTRAST,
                "case={tone:?}/{attrs}"
            );
        }
    }
}

#[test]
fn a_wide_cluster_under_the_selection_is_selected_whole() {
    let line = Line {
        runs: vec![run("界x", Tone::Base, Some(Tone::Term), 0)],
    };
    let desc = with_viewport(terminal(vec![line]), 0, Some(range((0, 1), (0, 2))));
    assert_eq!(desc.cells[0].bg, None, "case=wide-second-column");
    assert!(desc.cells[1].bg.is_some(), "case=next-cell-untouched");
}
