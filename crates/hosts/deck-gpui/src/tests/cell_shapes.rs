//! Window-level tests: box and block cells are painted as geometry (VT-62).

use gpui::{Background, Quad, Rgba};
use lattice_view_tree::{CursorShape, Line, Run, TerminalCursor, Tone, ViewNode, Widget};

use super::Harness;
use crate::describe::cell_geometry::{CellGrid, DeviceRect};
use crate::describe::terminal::{cell_metrics, describe_lines, tone_color};
use crate::describe::text_batch::text_batches;
use crate::fixtures::{Fixture, terminal_nodes};
use crate::tokens::color;

/// Attribute bits of VT-40.
const PLAIN: u8 = 0;
const DIM: u8 = 0b0010;
const BOLD: u8 = 0b0001;
const UNDERLINE: u8 = 0b1000;

fn run(text: &str, bg: Option<Tone>, attrs: u8) -> Line {
    Line {
        runs: vec![Run {
            text: text.to_owned(),
            tone: Tone::Term,
            bg,
            attrs,
        }],
    }
}

fn nodes(lines: Vec<Line>, cursor_col: u32, font_size: u32) -> Vec<ViewNode> {
    sized_nodes(8, lines, cursor_col, true, font_size)
}

fn sized_nodes(
    cols: u32,
    lines: Vec<Line>,
    cursor_col: u32,
    visible: bool,
    font_size: u32,
) -> Vec<ViewNode> {
    let mut nodes = terminal_nodes();
    for node in &mut nodes {
        node.widget = Widget::Terminal {
            cols,
            rows: 2,
            lines: lines.clone(),
            cursor: TerminalCursor {
                row: 0,
                col: cursor_col,
                visible,
                shape: CursorShape::Block,
                blink: false,
            },
            font_size,
        };
    }
    nodes
}

fn harness(lines: Vec<Line>, cursor_col: u32, font_size: u32, scale: f32) -> Harness {
    harness_of(nodes(lines, cursor_col, font_size), scale)
}

fn harness_of(nodes: Vec<ViewNode>, scale: f32) -> Harness {
    let mut fixture = Fixture::new(&[(0, Some("running"))]);
    fixture.v1_tree(0, nodes);
    let harness = Harness::new(fixture);
    harness.cx.simulate_scale_factor_change(scale);
    harness.cx.run_until_parked();
    harness
}

fn quads(harness: &mut Harness, color: Rgba) -> Vec<Quad> {
    let want = Background::from(color);
    harness
        .cx
        .update(|window, _| window.painted_quads())
        .into_iter()
        .filter(|quad| quad.background == want)
        .collect()
}

/// Device rectangle the terminal grid gives one cell.
fn cell(harness: &mut Harness, col: u32, row: u32, font_size: u32, scale: f32) -> DeviceRect {
    let bounds = harness
        .cx
        .debug_bounds("main:terminal")
        .expect("terminal renders");
    let metrics = cell_metrics(font_size);
    CellGrid {
        origin_x: bounds.origin.x.as_f32(),
        origin_y: bounds.origin.y.as_f32(),
        cell_w: metrics.cell_w,
        cell_h: metrics.cell_h,
        scale,
    }
    .rect(col, row, 1)
}

fn device(quad: &Quad) -> DeviceRect {
    let bounds = quad.bounds;
    let right = bounds.origin.x.0 + bounds.size.width.0;
    let bottom = bounds.origin.y.0 + bounds.size.height.0;
    DeviceRect {
        x0: bounds.origin.x.0.round() as i32,
        y0: bounds.origin.y.0.round() as i32,
        x1: right.round() as i32,
        y1: bottom.round() as i32,
    }
}

#[test]
fn vt62_box_cells_are_painted_as_quads_and_not_as_text() {
    for scale in [1.0, 2.0] {
        let lines = vec![run("a█a", None, PLAIN), run(" █", None, PLAIN)];
        let mut harness = harness(lines.clone(), 7, 13, scale);
        let want = [
            cell(&mut harness, 1, 0, 13, scale),
            cell(&mut harness, 1, 1, 13, scale),
        ];
        let got: Vec<_> = quads(&mut harness, tone_color(Tone::Term))
            .iter()
            .map(device)
            .collect();
        assert_eq!(got, want, "case=scale {scale}");
        assert_eq!(want[0].y1, want[1].y0, "stacked blocks share an edge");
        let text: Vec<_> = text_batches(&describe_lines(&lines).cells)
            .into_iter()
            .map(|batch| (batch.row, batch.col, batch.text))
            .collect();
        // The blocks at 0:1 and 1:1 are blank text; the letters stay text.
        assert_eq!(text, [(0, 0, "a a".to_owned())]);
    }
}

#[test]
fn vt101_underlined_cells_share_their_edges() {
    // The clusters after "a->" are batches of their own; the wide one spans two cells.
    let text = "a->é界b─ ";
    let tone = Tone::Ansi(2);
    let mut line = run(text, None, UNDERLINE);
    line.runs[0].tone = tone;
    let ink = gpui::Hsla::from(tone_color(tone));
    for scale in [1.0, 1.5, 2.0] {
        for font_size in 8..=32 {
            let lines = vec![line.clone(), run(" ", None, PLAIN)];
            let mut harness = harness_of(sized_nodes(9, lines, 8, false, font_size), scale);
            let first = cell(&mut harness, 0, 0, font_size, scale);
            let last = cell(&mut harness, 8, 0, font_size, scale);
            let mut spans: Vec<_> = harness
                .cx
                .update(|window, _| window.painted_underlines())
                .iter()
                .filter(|line| line.color == ink)
                .map(|line| {
                    let drawn = line.bounds.intersect(&line.content_mask.bounds);
                    let (x0, x1) = (drawn.left().0, drawn.right().0);
                    (x0.round() as i32, x1.round() as i32)
                })
                .collect();
            spans.sort_unstable();
            let case = format!("case=size {font_size} scale {scale} {spans:?}");
            assert_eq!(spans.first().map(|span| span.0), Some(first.x0), "{case}");
            assert_eq!(spans.last().map(|span| span.1), Some(last.x1), "{case}");
            assert!(spans.windows(2).all(|two| two[0].1 == two[1].0), "{case}");
        }
    }
}

#[test]
fn vt63_shade_and_dim_cells_scale_the_run_tone() {
    let lines = vec![run("▒", None, PLAIN), run("█", None, DIM)];
    let mut harness = harness(lines, 7, 13, 1.0);
    let tone = tone_color(Tone::Term);
    let half = Rgba {
        a: tone.a * 0.5,
        ..tone
    };
    let dim = Rgba {
        a: tone.a * 0.6,
        ..tone
    };
    assert_eq!(quads(&mut harness, half).len(), 1, "shade");
    assert_eq!(quads(&mut harness, dim).len(), 1, "dim");
}

#[test]
fn vt62_block_cursor_inverts_a_shape_cell() {
    let mut harness = harness(
        vec![run("▌", None, PLAIN), run(" ", None, PLAIN)],
        0,
        13,
        1.0,
    );
    let under = cell(&mut harness, 0, 0, 13, 1.0);
    let ink = quads(&mut harness, color::ACCENT_INK);
    let [ink] = &ink[..] else {
        panic!("one inverted quad, got {}", ink.len());
    };
    let ink = device(ink);
    assert_eq!(
        (ink.x0, ink.y0, ink.y1),
        (under.x0, under.y0, under.y1),
        "left half block"
    );
    assert!(ink.x1 < under.x1);
    let ground = quads(&mut harness, color::ACCENT);
    assert!(ground.iter().any(|quad| device(quad) == under));
}

#[test]
fn vt62_cell_backgrounds_meet_without_seams() {
    // Font size 12 has a fractional cell width and height.
    let ground = Tone::Ansi(4);
    let lines = vec![
        run("abcdefgh", Some(ground), PLAIN),
        run("████████", Some(ground), PLAIN),
    ];
    let mut harness = harness(lines, 7, 12, 1.0);
    let got: Vec<_> = quads(&mut harness, tone_color(ground))
        .iter()
        .map(device)
        .collect();
    let mut want = Vec::new();
    for row in 0..2 {
        for col in 0..8 {
            want.push(cell(&mut harness, col, row, 12, 1.0));
        }
    }
    assert_eq!(got, want);
}

#[test]
fn vt62_bold_line_cells_join_regular_ones() {
    let lines = vec![
        Line {
            runs: vec![
                run("─", None, BOLD).runs.remove(0),
                run("─", None, PLAIN).runs.remove(0),
            ],
        },
        run(" ", None, PLAIN),
    ];
    let mut harness = harness(lines, 7, 13, 1.0);
    let got: Vec<_> = quads(&mut harness, tone_color(Tone::Term))
        .iter()
        .map(device)
        .collect();
    assert!(!got.is_empty());
    let first = (got[0].y0, got[0].y1);
    assert!(got.iter().all(|r| (r.y0, r.y1) == first), "{got:?}");
}

#[test]
fn block_cursor_keeps_the_underline_of_a_shape_cell() {
    let lines = vec![run("─", None, UNDERLINE), run(" ", None, PLAIN)];
    let mut harness = harness(lines, 0, 13, 1.0);
    let ink = gpui::Hsla::from(color::ACCENT_INK);
    let underlines = harness.cx.update(|window, _| window.painted_underlines());
    assert!(
        underlines.iter().any(|line| line.color == ink),
        "inverted underline, got {underlines:?}"
    );
}
