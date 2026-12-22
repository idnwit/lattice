//! Device pixel geometry of cell shapes (VT-62).
//!
//! Every coordinate is a whole device pixel. A cell edge is rounded once from
//! its grid position, so two neighbours always share it and no seam appears.

use crate::describe::cell_shape::{Eighths, Shape, Weight};

/// A rectangle in device pixels; `x1` and `y1` are exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeviceRect {
    /// Left edge.
    pub(crate) x0: i32,
    /// Top edge.
    pub(crate) y0: i32,
    /// Right edge.
    pub(crate) x1: i32,
    /// Bottom edge.
    pub(crate) y1: i32,
}

/// One thing to paint for a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Prim {
    /// A filled rectangle.
    Rect(DeviceRect),
    /// A rounded outline, clipped to the cell.
    Ring {
        /// Outline bounds, larger than the cell.
        quad: DeviceRect,
        /// Corner radius.
        radius: i32,
        /// Outline width.
        width: i32,
    },
    /// A straight stroke between two points.
    Segment {
        /// Start point.
        from: (i32, i32),
        /// End point.
        to: (i32, i32),
        /// Stroke width.
        width: i32,
    },
}

/// Stroke widths in device pixels, shared by horizontal and vertical lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stroke {
    /// Light and double strokes.
    pub(crate) light: i32,
    /// Heavy strokes.
    pub(crate) heavy: i32,
}

/// Placement of a cell grid on the device.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CellGrid {
    /// Grid left edge in logical pixels.
    pub(crate) origin_x: f32,
    /// Grid top edge in logical pixels.
    pub(crate) origin_y: f32,
    /// Cell width in logical pixels.
    pub(crate) cell_w: f32,
    /// Cell height in logical pixels.
    pub(crate) cell_h: f32,
    /// Device pixels per logical pixel.
    pub(crate) scale: f32,
}

impl CellGrid {
    /// Device rectangle of `width` cells starting at `col`, `row`.
    pub(crate) fn rect(&self, col: u32, row: u32, width: u32) -> DeviceRect {
        let x = |col: u32| self.snap(self.origin_x + col as f32 * self.cell_w);
        let y = |row: u32| self.snap(self.origin_y + row as f32 * self.cell_h);
        DeviceRect {
            x0: x(col),
            y0: y(row),
            x1: x(col.saturating_add(width)),
            y1: y(row.saturating_add(1)),
        }
    }

    /// Stroke widths for this cell size. Weight is part of the character, so
    /// the bold attribute does not change them and bold lines join regular ones.
    pub(crate) fn stroke(&self) -> Stroke {
        let light = (self.cell_w * self.scale / LIGHT_PER_CELL_WIDTH)
            .round()
            .max(1.0) as i32;
        Stroke {
            light,
            heavy: 2 * light,
        }
    }

    fn snap(&self, logical: f32) -> i32 {
        (logical * self.scale).round() as i32
    }
}

/// A light stroke is this fraction of the cell width.
const LIGHT_PER_CELL_WIDTH: f32 = 8.0;

/// The primitives that draw `shape` in `cell`.
pub(crate) fn primitives(shape: Shape, cell: DeviceRect, stroke: Stroke) -> Vec<Prim> {
    match shape {
        Shape::Arms(arms) => {
            let mut rects = Vec::new();
            for side in 0..4 {
                arm(&mut rects, &arms, side, cell, stroke);
            }
            disjoint(rects).into_iter().map(Prim::Rect).collect()
        }
        Shape::Dash {
            vertical,
            weight,
            count,
        } => dashes(cell, vertical, stroke.of(weight), i32::from(count)),
        Shape::Arc { down, right } => vec![arc(cell, down, right, stroke.light)],
        Shape::Diagonal { rising, falling } => diagonals(cell, rising, falling, stroke.light),
        Shape::Blocks(rects) => rects.iter().map(|r| block(cell, *r)).collect(),
        Shape::Shade(_) => vec![Prim::Rect(cell)],
    }
}

impl Stroke {
    fn of(self, weight: Weight) -> i32 {
        match weight {
            Weight::Heavy => self.heavy,
            _ => self.light,
        }
    }
}

/// A one-dimensional span: the position and thickness of one stroke.
#[derive(Clone, Copy)]
struct Band {
    pos: i32,
    len: i32,
}

fn centered(length: i32, width: i32) -> Band {
    Band {
        pos: (length - width).div_euclid(2),
        len: width,
    }
}

/// The two strokes of a double line, low side first.
fn double_bands(length: i32, light: i32) -> [Band; 2] {
    let pos = (length - 3 * light).div_euclid(2);
    [
        Band { pos, len: light },
        Band {
            pos: pos + 2 * light,
            len: light,
        },
    ]
}

/// Sides are numbered up, right, down, left.
fn is_horizontal(side: usize) -> bool {
    side % 2 == 1
}

fn is_positive(side: usize) -> bool {
    side == 1 || side == 2
}

/// The same covered pixels as rectangles that never overlap, so a translucent
/// (dim) tone is not painted twice where arms cross.
fn disjoint(rects: Vec<DeviceRect>) -> Vec<DeviceRect> {
    let mut out: Vec<DeviceRect> = Vec::new();
    for rect in rects {
        let pieces = out.iter().fold(vec![rect], |pieces, taken| {
            pieces
                .into_iter()
                .flat_map(|piece| subtract(piece, *taken))
                .collect()
        });
        out.extend(pieces);
    }
    out
}

/// The parts of `rect` outside `taken`: above, below, left, and right of it.
fn subtract(rect: DeviceRect, taken: DeviceRect) -> impl Iterator<Item = DeviceRect> {
    let DeviceRect { x0, y0, x1, y1 } = rect;
    let (top, bottom) = (y0.max(taken.y0), y1.min(taken.y1));
    let apart = x1 <= taken.x0 || taken.x1 <= x0 || top >= bottom;
    let part = |x0, y0, x1, y1| DeviceRect { x0, y0, x1, y1 };
    let parts = if apart {
        [rect, part(0, 0, 0, 0), part(0, 0, 0, 0), part(0, 0, 0, 0)]
    } else {
        [
            part(x0, y0, x1, top),
            part(x0, bottom, x1, y1),
            part(x0, top, taken.x0, bottom),
            part(taken.x1, top, x1, bottom),
        ]
    };
    parts.into_iter().filter(|p| p.x0 < p.x1 && p.y0 < p.y1)
}

/// Pushes the one or two rectangles of the arm on `side`.
fn arm(
    out: &mut Vec<DeviceRect>,
    arms: &[Weight; 4],
    side: usize,
    cell: DeviceRect,
    stroke: Stroke,
) {
    let (w, h) = (cell.x1 - cell.x0, cell.y1 - cell.y0);
    let (along, across) = if is_horizontal(side) { (w, h) } else { (h, w) };
    let Some(&weight) = arms.get(side) else {
        return;
    };
    let strokes: Vec<(Band, Option<usize>)> = match weight {
        Weight::None => return,
        Weight::Double => double_bands(across, stroke.light)
            .into_iter()
            .zip([Some(0), Some(1)])
            .collect(),
        _ => vec![(centered(across, stroke.of(weight)), None)],
    };
    for (cross, half) in strokes {
        let end = inner_end(arms, side, half, along, stroke);
        let (from, to) = if is_positive(side) {
            (end.pos, along)
        } else {
            (0, end.pos + end.len)
        };
        out.push(place(cell, is_horizontal(side), from, to, cross));
    }
}

/// The band on the along axis where an arm stops near the center. `half` is
/// the stroke of a double arm: `0` for its low side, `1` for its high side.
fn inner_end(
    arms: &[Weight; 4],
    side: usize,
    half: Option<usize>,
    along: i32,
    stroke: Stroke,
) -> Band {
    let [up, right, down, left] = *arms;
    // Perpendicular arms, low side first.
    let across = if is_horizontal(side) {
        [up, down]
    } else {
        [left, right]
    };
    let opposite = [down, left, up, right].get(side).copied();
    let [low, high] = double_bands(along, stroke.light);
    let (near, far) = if is_positive(side) {
        (high, low)
    } else {
        (low, high)
    };
    let single = across
        .iter()
        .filter(|w| matches!(w, Weight::Light | Weight::Heavy))
        .map(|w| stroke.of(*w))
        .max();
    let own = arms.get(side).map_or(stroke.light, |w| stroke.of(*w));
    let middle = centered(along, single.unwrap_or(own));
    let double = across.map(|w| w == Weight::Double);
    match (half, double) {
        (Some(0), [true, _]) | (Some(1), [_, true]) => near,
        (Some(0), [_, true]) | (Some(1), [true, _]) => far,
        (Some(_), _) | (None, [false, false]) => middle,
        (None, [true, true]) if opposite == Some(Weight::None) => near,
        (None, [true, true]) => middle,
        (None, _) => far,
    }
}

/// Maps an along span and a cross band into the cell.
fn place(cell: DeviceRect, horizontal: bool, from: i32, to: i32, cross: Band) -> DeviceRect {
    let (lo, hi) = (cross.pos, cross.pos + cross.len);
    let (x0, y0, x1, y1) = if horizontal {
        (from, lo, to, hi)
    } else {
        (lo, from, hi, to)
    };
    DeviceRect {
        x0: cell.x0 + x0,
        y0: cell.y0 + y0,
        x1: cell.x0 + x1,
        y1: cell.y0 + y1,
    }
}

/// Splits the cell into one part per dash, each ending in its gap, so the
/// spacing stays even across neighbouring cells. A cell too narrow for `count`
/// dashes of one pixel plus one gap pixel gets as many as fit, at least one.
fn dashes(cell: DeviceRect, vertical: bool, width: i32, count: i32) -> Vec<Prim> {
    let (w, h) = (cell.x1 - cell.x0, cell.y1 - cell.y0);
    let (along, across) = if vertical { (h, w) } else { (w, h) };
    let count = count.min(along / 2).max(1);
    (0..count)
        .map(|part| {
            let (start, end) = (along * part / count, along * (part + 1) / count);
            let gap = ((end - start) / 3).max(1).min(end - start - 1);
            let from = start + gap / 2;
            let to = end - (gap - gap / 2);
            let cross = centered(across, width);
            Prim::Rect(place(cell, !vertical, from, to, cross))
        })
        .collect()
}

/// A quarter circle that continues the light lines of both joined edges. The
/// ring is twice the size of the joined quadrant and the cell clips the rest.
fn arc(cell: DeviceRect, down: bool, right: bool, width: i32) -> Prim {
    let x = cell.x0 + centered(cell.x1 - cell.x0, width).pos;
    let y = cell.y0 + centered(cell.y1 - cell.y0, width).pos;
    let reach_x = if right {
        cell.x1 - x
    } else {
        x + width - cell.x0
    };
    let reach_y = if down {
        cell.y1 - y
    } else {
        y + width - cell.y0
    };
    let x0 = if right { x } else { x + width - 2 * reach_x };
    let y0 = if down { y } else { y + width - 2 * reach_y };
    Prim::Ring {
        quad: DeviceRect {
            x0,
            y0,
            x1: x0 + 2 * reach_x,
            y1: y0 + 2 * reach_y,
        },
        radius: reach_x.min(reach_y),
        width,
    }
}

fn diagonals(cell: DeviceRect, rising: bool, falling: bool, width: i32) -> Vec<Prim> {
    let segment = |from, to| Prim::Segment { from, to, width };
    let rising = rising.then(|| segment((cell.x0, cell.y1), (cell.x1, cell.y0)));
    let falling = falling.then(|| segment((cell.x0, cell.y0), (cell.x1, cell.y1)));
    rising.into_iter().chain(falling).collect()
}

fn block(cell: DeviceRect, part: Eighths) -> Prim {
    let (w, h) = (cell.x1 - cell.x0, cell.y1 - cell.y0);
    let at = |length: i32, eighth: u8| (length * i32::from(eighth) + 4).div_euclid(8);
    Prim::Rect(DeviceRect {
        x0: cell.x0 + at(w, part.x0),
        y0: cell.y0 + at(h, part.y0),
        x1: cell.x0 + at(w, part.x1),
        y1: cell.y0 + at(h, part.y1),
    })
}

#[cfg(test)]
#[path = "cell_geometry_tests.rs"]
mod tests;
