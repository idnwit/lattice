//! Paints cell backgrounds and cell shapes on one canvas per grid (VT-62).
//!
//! All edges are whole device pixels from `cell_geometry`, so backgrounds and
//! strokes of neighbour cells meet without seams.

use crate::describe::selection::SelectionSpan;
use crate::tokens::color;
use gpui::{
    BorderStyle, Bounds, ContentMask, IntoElement, PathBuilder, Pixels, Point, Rgba, Styled,
    Window, canvas, fill, point, px, quad, size, transparent_black,
};

use crate::describe::cell_geometry::{CellGrid, DeviceRect, Prim, primitives};
use crate::describe::cell_shape::{Shape, cell_shape};
use crate::describe::terminal::CellDesc;

/// The geometry one cell draws instead of a glyph.
#[derive(Clone, Copy)]
pub(crate) struct Ink {
    /// What to draw.
    pub(crate) shape: Shape,
    /// Run tone, already dimmed.
    pub(crate) color: Rgba,
}

/// One cell with something to paint.
#[derive(Clone, Copy)]
pub(crate) struct PaintCell {
    /// Grid row.
    pub(crate) row: u32,
    /// Grid column.
    pub(crate) col: u32,
    /// Column span.
    pub(crate) width: u32,
    /// Background, absent for the terminal ground.
    pub(crate) bg: Option<Rgba>,
    /// Shape, absent for cells the font draws.
    pub(crate) ink: Option<Ink>,
}

impl Ink {
    /// Box and block characters are drawn as geometry, one cell wide (VT-62).
    pub(crate) fn of(cell: &CellDesc, color: Rgba) -> Option<Self> {
        let shape = cell_shape(&cell.text).filter(|_| cell.width == 1)?;
        Some(Self { shape, color })
    }
}

impl PaintCell {
    /// The selection fill of one row, under the text (VT-67, VT-68).
    pub(crate) fn selection(span: &SelectionSpan) -> Self {
        Self {
            row: span.row,
            col: span.col,
            width: span.width,
            bg: Some(color::ACCENT_BORDER),
            ink: None,
        }
    }

    /// The background and shape of `cell`; `None` when it has neither.
    pub(crate) fn of(cell: &CellDesc, color: Rgba) -> Option<Self> {
        let ink = Ink::of(cell, color);
        (cell.bg.is_some() || ink.is_some()).then_some(Self {
            row: cell.row,
            col: cell.col,
            width: cell.width,
            bg: cell.bg,
            ink,
        })
    }
}

/// A canvas over the grid that paints every background, then every shape.
pub(crate) fn cell_canvas(cells: Vec<PaintCell>, cell_w: f32, cell_h: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let grid = CellGrid {
                origin_x: bounds.origin.x.as_f32(),
                origin_y: bounds.origin.y.as_f32(),
                cell_w,
                cell_h,
                scale: window.scale_factor(),
            };
            paint_cells(&cells, &grid, window);
        },
    )
    .absolute()
    .inset_0()
}

fn paint_cells(cells: &[PaintCell], grid: &CellGrid, window: &mut Window) {
    let device = Device(grid.scale);
    for cell in cells {
        if let Some(bg) = cell.bg {
            let rect = grid.rect(cell.col, cell.row, cell.width);
            window.paint_quad(fill(device.bounds(rect), bg));
        }
    }
    for cell in cells {
        let Some(ink) = cell.ink else {
            continue;
        };
        let rect = grid.rect(cell.col, cell.row, cell.width);
        let color = Rgba {
            a: ink.color.a * ink.shape.opacity(),
            ..ink.color
        };
        for prim in primitives(ink.shape, rect, grid.stroke()) {
            device.paint(prim, rect, color, window);
        }
    }
}

/// Converts device pixels back to logical pixels at this scale factor.
#[derive(Clone, Copy)]
pub(crate) struct Device(pub(crate) f32);

impl Device {
    /// A distance in logical pixels.
    pub(crate) fn length(self, value: i32) -> Pixels {
        px(value as f32 / self.0)
    }

    fn point(self, (x, y): (i32, i32)) -> Point<Pixels> {
        point(self.length(x), self.length(y))
    }

    /// A rectangle in logical pixels.
    pub(crate) fn bounds(self, rect: DeviceRect) -> Bounds<Pixels> {
        Bounds::new(
            self.point((rect.x0, rect.y0)),
            size(
                self.length(rect.x1 - rect.x0),
                self.length(rect.y1 - rect.y0),
            ),
        )
    }

    fn paint(self, prim: Prim, cell: DeviceRect, color: Rgba, window: &mut Window) {
        match prim {
            Prim::Rect(rect) => window.paint_quad(fill(self.bounds(rect), color)),
            Prim::Ring {
                quad: ring,
                radius,
                width,
            } => {
                let mask = ContentMask {
                    bounds: self.bounds(cell),
                };
                window.with_content_mask(Some(mask), |window| {
                    window.paint_quad(quad(
                        self.bounds(ring),
                        self.length(radius),
                        transparent_black(),
                        self.length(width),
                        color,
                        BorderStyle::Solid,
                    ));
                });
            }
            Prim::Segment { from, to, width } => {
                let mut path = PathBuilder::stroke(self.length(width));
                path.move_to(self.point(from));
                path.line_to(self.point(to));
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        }
    }
}
