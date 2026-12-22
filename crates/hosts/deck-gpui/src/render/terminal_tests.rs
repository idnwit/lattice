use lattice_view_tree::{CursorShape, Line, Run, TerminalCursor, Tone};

use super::*;
use crate::describe::terminal::describe_terminal;

fn terminal_with_cursor(col: u32) -> TerminalDesc {
    let lines = vec![Line {
        runs: vec![Run {
            text: "界x".to_owned(),
            tone: Tone::Term,
            bg: None,
            attrs: 0,
        }],
    }];
    let cursor = TerminalCursor {
        row: 0,
        col,
        visible: true,
        shape: CursorShape::Block,
        blink: false,
    };
    describe_terminal(4, 1, &lines, &cursor, 13)
}

#[test]
fn cursor_cell_requires_the_leading_cell() {
    let desc = terminal_with_cursor(1);
    let spec = GridSpec {
        cols: 4,
        rows: 1,
        font_size: desc.font_size,
        cell_w: desc.cell_w,
        cell_h: desc.cell_h,
        cells: &desc.cells,
        cursor: Some(&desc.cursor),
        selection: &[],
    };
    assert!(cursor_cell(&desc.cursor, &spec).is_none());
    let lead = terminal_with_cursor(0);
    let spec = GridSpec {
        cols: 4,
        rows: 1,
        font_size: lead.font_size,
        cell_w: lead.cell_w,
        cell_h: lead.cell_h,
        cells: &lead.cells,
        cursor: Some(&lead.cursor),
        selection: &[],
    };
    let cell = cursor_cell(&lead.cursor, &spec).expect("lead cell exists");
    assert_eq!((cell.col, cell.width, cell.text.as_str()), (0, 2, "界"));
}
