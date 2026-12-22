use super::*;
use crate::describe::cell_shape::cell_shape;
use crate::describe::terminal::cell_metrics;

/// Edge weights of U+2500–U+257F in up, right, down, left order, derived from
/// the Unicode character names: 0 none, 1 light, 2 heavy, 3 double.
const EDGE_WEIGHTS: [&str; 16] = [
    "0101 0202 1010 2020 dash dash dash dash",
    "dash dash dash dash 0110 0210 0120 0220",
    "0011 0012 0021 0022 1100 1200 2100 2200",
    "1001 1002 2001 2002 1110 1210 2110 1120",
    "2120 2210 1220 2220 1011 1012 2011 1021",
    "2021 2012 1022 2022 0111 0112 0211 0212",
    "0121 0122 0221 0222 1101 1102 1201 1202",
    "2101 2102 2201 2202 1111 1112 1211 1212",
    "2111 1121 2121 2112 2211 1122 1221 2212",
    "1222 2122 2221 2222 dash dash dash dash",
    "0303 3030 0310 0130 0330 0013 0031 0033",
    "1300 3100 3300 1003 3001 3003 1310 3130",
    "3330 1013 3031 3033 0313 0131 0333 1303",
    "3101 3303 1313 3131 3333 0110 0011 1001",
    "1100 diag diag diag 0001 1000 0100 0010",
    "0002 2000 0200 0020 0201 1020 0102 2010",
];

/// Font size 13 at scales 1 and 2, and a size whose cells are fractional.
const GRIDS: [(f32, f32, f32); 3] = [(7.8, 20.0, 1.0), (7.8, 20.0, 2.0), (7.2, 18.46, 1.0)];

fn grid((cell_w, cell_h, scale): (f32, f32, f32)) -> CellGrid {
    CellGrid {
        origin_x: 10.3,
        origin_y: 5.7,
        cell_w,
        cell_h,
        scale,
    }
}

fn prims(ch: char, grid: &CellGrid, col: u32, row: u32) -> Vec<Prim> {
    let shape = cell_shape(&ch.to_string()).expect("character has a shape");
    primitives(shape, grid.rect(col, row, 1), grid.stroke())
}

fn covered(prims: &[Prim], x: i32, y: i32) -> bool {
    prims.iter().any(|prim| match prim {
        Prim::Rect(r) => x >= r.x0 && x < r.x1 && y >= r.y0 && y < r.y1,
        Prim::Ring { quad, width, .. } => {
            let outer = x >= quad.x0 && x < quad.x1 && y >= quad.y0 && y < quad.y1;
            let inner = x >= quad.x0 + width
                && x < quad.x1 - width
                && y >= quad.y0 + width
                && y < quad.y1 - width;
            outer && !inner
        }
        Prim::Segment { .. } => false,
    })
}

/// Covered pixel runs along one edge of the cell, as `(start, length)`.
fn edge_runs(prims: &[Prim], cell: DeviceRect, edge: usize) -> Vec<(i32, i32)> {
    let pixels: Vec<(i32, i32)> = match edge {
        0 => (cell.x0..cell.x1).map(|x| (x, cell.y0)).collect(),
        1 => (cell.y0..cell.y1).map(|y| (cell.x1 - 1, y)).collect(),
        2 => (cell.x0..cell.x1).map(|x| (x, cell.y1 - 1)).collect(),
        _ => (cell.y0..cell.y1).map(|y| (cell.x0, y)).collect(),
    };
    let mut runs: Vec<(i32, i32)> = Vec::new();
    for (index, (x, y)) in (0..).zip(pixels) {
        if !covered(prims, x, y) {
            continue;
        }
        match runs.last_mut() {
            Some((start, len)) if *start + *len == index => *len += 1,
            _ => runs.push((index, 1)),
        }
    }
    runs
}

#[test]
fn vt62_line_characters_reach_their_edges_with_their_weight() {
    let tokens = EDGE_WEIGHTS.iter().flat_map(|row| row.split(' '));
    for (code, want) in (0x2500..).zip(tokens) {
        let ch = char::from_u32(code).expect("box code point");
        if want == "dash" || want == "diag" {
            continue;
        }
        for params in GRIDS {
            let grid = grid(params);
            let (cell, stroke) = (grid.rect(1, 1, 1), grid.stroke());
            let prims = prims(ch, &grid, 1, 1);
            for (edge, weight) in want.chars().enumerate() {
                let lengths: Vec<i32> = edge_runs(&prims, cell, edge)
                    .iter()
                    .map(|(_, len)| *len)
                    .collect();
                let want = match weight {
                    '0' => vec![],
                    '1' => vec![stroke.light],
                    '2' => vec![stroke.heavy],
                    _ => vec![stroke.light, stroke.light],
                };
                assert_eq!(lengths, want, "case={ch} edge={edge} grid={params:?}");
            }
        }
    }
}

#[test]
fn vt62_neighbour_cells_share_edges_and_stroke_positions() {
    for params in GRIDS {
        let grid = grid(params);
        for col in 0..40 {
            let (left, right) = (grid.rect(col, 0, 1), grid.rect(col + 1, 0, 1));
            assert_eq!(left.x1, right.x0, "case={params:?} col={col}");
            let (top, bottom) = (grid.rect(0, col, 1), grid.rect(0, col + 1, 1));
            assert_eq!(top.y1, bottom.y0, "case={params:?} row={col}");
        }
        for ch in ['│', '┃', '║'] {
            let upper = edge_runs(&prims(ch, &grid, 3, 1), grid.rect(3, 1, 1), 2);
            let lower = edge_runs(&prims(ch, &grid, 3, 2), grid.rect(3, 2, 1), 0);
            assert_eq!(upper, lower, "case={ch} {params:?}");
            assert!(!upper.is_empty(), "case={ch}");
        }
        for ch in ['─', '━', '═'] {
            let left = edge_runs(&prims(ch, &grid, 3, 1), grid.rect(3, 1, 1), 1);
            let right = edge_runs(&prims(ch, &grid, 4, 1), grid.rect(4, 1, 1), 3);
            assert_eq!(left, right, "case={ch} {params:?}");
            assert!(!left.is_empty(), "case={ch}");
        }
    }
}

#[test]
fn vt62_stroke_width_follows_cell_size_and_scale() {
    for (cell_w, scale, light) in [(7.8, 1.0, 1), (7.8, 2.0, 2), (19.2, 1.0, 2), (4.8, 1.0, 1)] {
        let grid = grid((cell_w, 20.0, scale));
        let case = format!("cell_w={cell_w} scale={scale}");
        assert_eq!(
            grid.stroke(),
            Stroke {
                light,
                heavy: 2 * light
            },
            "case={case}"
        );
    }
}

#[test]
fn vt62_double_corners_keep_the_inner_gap() {
    let grid = grid((8.0, 20.0, 1.0));
    // In an 8 by 20 cell with 1px strokes the double strokes sit at columns 2
    // and 4 and rows 8 and 10; the single stroke and the gap are 3 and 9.
    for ch in ['╔', '╗', '╚', '╝', '╠', '╣', '╦', '╩', '╬'] {
        let prims = prims(ch, &grid, 0, 0);
        let cell = grid.rect(0, 0, 1);
        assert!(
            !covered(&prims, cell.x0 + 3, cell.y0 + 9),
            "case={ch} center stays open"
        );
    }
    for ch in ['╪', '╫', '┼'] {
        let prims = prims(ch, &grid, 0, 0);
        let cell = grid.rect(0, 0, 1);
        assert!(
            covered(&prims, cell.x0 + 3, cell.y0 + 9),
            "case={ch} the single stroke crosses"
        );
    }
}

/// `GRIDS` plus the small font sizes, where cells are a few pixels wide.
fn all_grids() -> Vec<CellGrid> {
    let small = [8, 9].into_iter().flat_map(|size| {
        let metrics = cell_metrics(size);
        [1.0, 1.25].map(|scale| (metrics.cell_w, metrics.cell_h, scale))
    });
    GRIDS.into_iter().chain(small).map(grid).collect()
}

/// The rectangles of every line character in cells of varying rounded size.
fn line_rects(mut check: impl FnMut(&str, DeviceRect, &[DeviceRect])) {
    for grid in all_grids() {
        let stroke = grid.stroke();
        for col in 0..8 {
            for ch in (0x2500..=0x257F).filter_map(char::from_u32) {
                let shape = cell_shape(&ch.to_string()).expect("box shape");
                let cell = grid.rect(col, col, 1);
                let rects: Vec<DeviceRect> = primitives(shape, cell, stroke)
                    .into_iter()
                    .filter_map(|prim| match prim {
                        Prim::Rect(rect) => Some(rect),
                        _ => None,
                    })
                    .collect();
                check(&format!("{ch} {grid:?} {stroke:?} col={col}"), cell, &rects);
            }
        }
    }
}

#[test]
fn vt62_line_rectangles_never_overlap() {
    line_rects(|case, _, rects| {
        for (index, a) in rects.iter().enumerate() {
            for b in &rects[index + 1..] {
                let apart = a.x1 <= b.x0 || b.x1 <= a.x0 || a.y1 <= b.y0 || b.y1 <= a.y0;
                assert!(apart, "case={case} {a:?} {b:?}");
            }
        }
    });
}

#[test]
fn vt62_line_rectangles_stay_inside_their_cell() {
    line_rects(|case, cell, rects| {
        for r in rects {
            let inside = r.x0 >= cell.x0 && r.x1 <= cell.x1 && r.y0 >= cell.y0 && r.y1 <= cell.y1;
            assert!(inside && r.x0 < r.x1 && r.y0 < r.y1, "case={case} {r:?}");
        }
    });
}

/// Start and end of each dash along the line, relative to the cell.
fn dash_spans(ch: char, grid: &CellGrid, col: u32, vertical: bool) -> Vec<(i32, i32)> {
    let cell = grid.rect(col, col, 1);
    prims(ch, grid, col, col)
        .into_iter()
        .map(|prim| match prim {
            Prim::Rect(r) if vertical => (r.y0 - cell.y0, r.y1 - cell.y0),
            Prim::Rect(r) => (r.x0 - cell.x0, r.x1 - cell.x0),
            other => panic!("case={ch} dash is a rectangle: {other:?}"),
        })
        .collect()
}

#[test]
fn vt62_dashes_stay_visible_and_separate_in_narrow_cells() {
    let dashes = [
        ('┄', 3, false),
        ('┅', 3, false),
        ('┆', 3, true),
        ('┇', 3, true),
        ('┈', 4, false),
        ('┉', 4, false),
        ('┊', 4, true),
        ('┋', 4, true),
        ('╌', 2, false),
        ('╍', 2, false),
        ('╎', 2, true),
        ('╏', 2, true),
    ];
    for grid in all_grids() {
        for ((ch, count, vertical), col) in
            dashes.into_iter().flat_map(|d| (0..8).map(move |c| (d, c)))
        {
            let cell = grid.rect(col, col, 1);
            let along = if vertical {
                cell.y1 - cell.y0
            } else {
                cell.x1 - cell.x0
            };
            let spans = dash_spans(ch, &grid, col, vertical);
            let case = format!("{ch} {grid:?} col={col} {spans:?}");
            // Each dash needs one pixel and one gap pixel.
            let want = count.min(along / 2).max(1);
            assert_eq!(spans.len(), want as usize, "case={case}");
            assert!(spans.iter().all(|(a, b)| b > a), "case={case}");
            assert!(spans.windows(2).all(|w| w[0].1 < w[1].0), "case={case}");
            let (first, last) = (spans[0], spans[spans.len() - 1]);
            assert!(first.0 + along - last.1 >= 1, "cells stay apart: {case}");
        }
    }
}

#[test]
fn vt62_rounded_corners_are_rings_and_diagonals_join_corners() {
    let grid = grid((8.0, 20.0, 1.0));
    let c = grid.rect(0, 0, 1);
    for ch in ['╭', '╮', '╯', '╰'] {
        let prims = prims(ch, &grid, 0, 0);
        assert!(matches!(prims[..], [Prim::Ring { .. }]), "case={ch}");
    }
    let rising = ((c.x0, c.y1), (c.x1, c.y0));
    let falling = ((c.x0, c.y0), (c.x1, c.y1));
    for (ch, want) in [
        ('╱', vec![rising]),
        ('╲', vec![falling]),
        ('╳', vec![rising, falling]),
    ] {
        let ends: Vec<_> = prims(ch, &grid, 0, 0)
            .into_iter()
            .map(|prim| match prim {
                Prim::Segment { from, to, .. } => (from, to),
                other => panic!("case={ch} {other:?}"),
            })
            .collect();
        assert_eq!(ends, want, "case={ch}");
    }
}

/// Eighths of the cell that the pixels of an 8 by 8 cell cover, as a mask.
fn eighth_mask(ch: char) -> u64 {
    let grid = CellGrid {
        origin_x: 0.0,
        origin_y: 0.0,
        cell_w: 8.0,
        cell_h: 8.0,
        scale: 1.0,
    };
    let prims = prims(ch, &grid, 0, 0);
    (0..64)
        .filter(|bit| covered(&prims, bit % 8, bit / 8))
        .fold(0, |mask, bit| mask | 1 << bit)
}

fn region(x: std::ops::Range<i32>, y: std::ops::Range<i32>) -> u64 {
    (0..64)
        .filter(|bit| x.contains(&(bit % 8)) && y.contains(&(bit / 8)))
        .fold(0, |mask, bit| mask | 1 << bit)
}

#[test]
fn vt62_block_elements_fill_their_fraction_of_the_cell() {
    let (ul, ur) = (region(0..4, 0..4), region(4..8, 0..4));
    let (ll, lr) = (region(0..4, 4..8), region(4..8, 4..8));
    let mut cases = vec![
        ('▀', region(0..8, 0..4)),
        ('▐', region(4..8, 0..8)),
        ('▔', region(0..8, 0..1)),
        ('▕', region(7..8, 0..8)),
        ('▖', ll),
        ('▗', lr),
        ('▘', ul),
        ('▙', ul | ll | lr),
        ('▚', ul | lr),
        ('▛', ul | ur | ll),
        ('▜', ul | ur | lr),
        ('▝', ur),
        ('▞', ur | ll),
        ('▟', ur | ll | lr),
    ];
    for (n, ch) in (1..).zip(['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█']) {
        cases.push((ch, region(0..8, 8 - n..8)));
    }
    for (n, ch) in (1..).zip(['▏', '▎', '▍', '▌', '▋', '▊', '▉']) {
        cases.push((ch, region(0..n, 0..8)));
    }
    for ch in ['░', '▒', '▓'] {
        cases.push((ch, u64::MAX));
    }
    assert_eq!(cases.len(), 32, "U+2580–U+259F");
    for (ch, want) in cases {
        assert_eq!(eighth_mask(ch), want, "case={ch}");
    }
}
