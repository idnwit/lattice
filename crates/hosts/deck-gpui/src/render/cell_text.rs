//! Paints the text of a cell grid on one canvas, batch by batch.
//!
//! A batch is shaped once, but each of its glyphs is placed and clipped by its
//! own cell (VT-95). Shaped advances therefore never move a glyph.

use gpui::{
    App, Bounds, ContentMask, Font, FontFeatures, FontId, FontStyle, FontWeight, GlyphId, Hsla,
    IntoElement, LineLayout, Pixels, Point, ShapedLine, SharedString, Styled, TextAlign, TextRun,
    UnderlineStyle, Window, canvas, point, px, underline_y_offset,
};

use crate::describe::cell_geometry::CellGrid;
use crate::describe::text_batch::{TextBatch, TextStyle};
use crate::render::cell_paint::Device;
use crate::tokens::{font, layout::HAIRLINE, typo};

// TBD: tokens.json has no terminal bold weight; standard CSS bold is 700.
/// Font weight of the `bold` run attribute.
const TERMINAL_BOLD_WEIGHT: u16 = 700;

/// Font size and cell box of a grid, in logical pixels.
#[derive(Clone, Copy)]
pub(crate) struct TextMetrics {
    /// Font size.
    pub(crate) font_size: f32,
    /// Cell width.
    pub(crate) cell_w: f32,
    /// Cell height.
    pub(crate) cell_h: f32,
}

/// A canvas over the grid that paints `batches`.
pub(crate) fn text_canvas(batches: Vec<TextBatch>, metrics: TextMetrics) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let grid = TextGrid::new(bounds.origin, metrics, window.scale_factor());
            for batch in &batches {
                grid.paint(batch, window, cx);
            }
        },
    )
    .absolute()
    .inset_0()
}

/// The grid of one paint pass.
struct TextGrid {
    cells: CellGrid,
    font_size: Pixels,
    /// Cell height in whole device pixels.
    line_height: Pixels,
}

/// Where one glyph of an ASCII batch is drawn.
struct PlacedGlyph {
    font: FontId,
    id: GlyphId,
    /// Start of the baseline.
    origin: Point<Pixels>,
    /// The cell of the glyph.
    clip: Bounds<Pixels>,
}

impl TextGrid {
    fn new(origin: Point<Pixels>, metrics: TextMetrics, scale: f32) -> Self {
        let height = (metrics.cell_h * scale).round() as i32;
        Self {
            cells: CellGrid {
                origin_x: origin.x.as_f32(),
                origin_y: origin.y.as_f32(),
                cell_w: metrics.cell_w,
                cell_h: metrics.cell_h,
                scale,
            },
            font_size: px(metrics.font_size),
            line_height: Device(scale).length(height),
        }
    }

    /// The box of `width` cells, with the edges its background has.
    fn cell(&self, row: u32, col: u32, width: u32) -> Bounds<Pixels> {
        Device(self.cells.scale).bounds(self.cells.rect(col, row, width))
    }

    /// Places every glyph of an ASCII batch in its own cell (VT-95).
    fn place(&self, batch: &TextBatch, line: &LineLayout) -> impl Iterator<Item = PlacedGlyph> {
        let leading = (self.line_height - line.ascent - line.descent) / 2.0;
        let baseline = leading + line.ascent;
        line.runs.iter().flat_map(move |run| {
            run.glyphs.iter().map(move |glyph| {
                let col = batch.col.saturating_add(cell_index(glyph.index));
                let clip = self.cell(batch.row, col, 1);
                PlacedGlyph {
                    font: run.font_id,
                    id: glyph.id,
                    origin: clip.origin + point(px(0.0), baseline + glyph.position.y),
                    clip,
                }
            })
        })
    }

    fn paint(&self, batch: &TextBatch, window: &mut Window, cx: &mut App) {
        let bounds = self.cell(batch.row, batch.col, batch.width);
        if !bounds.intersects(&window.content_mask().bounds) {
            return;
        }
        let line = window.text_system().shape_line(
            SharedString::from(batch.text.clone()),
            self.font_size,
            &[text_run(batch)],
            None,
        );
        if batch.is_ascii() {
            window.paint_layer(|window| {
                self.paint_ascii(batch, &line, window);
                self.paint_underline(batch, &line, bounds, window);
            });
        } else {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                // A glyph the atlas refuses stays blank; the others still draw.
                let _painted = line.paint(
                    bounds.origin,
                    self.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            });
            self.paint_underline(batch, &line, bounds, window);
        }
    }

    fn paint_ascii(&self, batch: &TextBatch, line: &ShapedLine, window: &mut Window) {
        let color = Hsla::from(batch.style.color);
        for glyph in self.place(batch, line) {
            let mask = ContentMask { bounds: glyph.clip };
            window.with_content_mask(Some(mask), |window| {
                // A glyph the atlas refuses stays blank; the others still draw.
                let _painted =
                    window.paint_glyph(glyph.origin, glyph.font, glyph.id, line.font_size, color);
            });
        }
    }

    /// Underlines `bounds` from edge to edge (VT-101).
    fn paint_underline(
        &self,
        batch: &TextBatch,
        line: &LineLayout,
        bounds: Bounds<Pixels>,
        window: &mut Window,
    ) {
        if !batch.style.underline {
            return;
        }
        let top = underline_y_offset(self.line_height, line.ascent, line.descent);
        let style = UnderlineStyle {
            thickness: px(HAIRLINE),
            color: Some(Hsla::from(batch.style.color)),
            wavy: false,
        };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let start = bounds.origin + point(px(0.0), top);
            window.paint_underline(start, bounds.size.width, &style);
        });
    }
}

/// The cell offset of a byte of an ASCII batch.
fn cell_index(byte: usize) -> u32 {
    u32::try_from(byte).unwrap_or(u32::MAX)
}

fn text_run(batch: &TextBatch) -> TextRun {
    TextRun {
        len: batch.text.len(),
        font: batch_font(&batch.style, batch.is_ascii()),
        color: Hsla::from(batch.style.color),
        background_color: None,
        // The grid draws it, as wide as the cells.
        underline: None,
        strikethrough: None,
    }
}

/// The font of a batch. Cells shaped together must not join into ligatures
/// (VT-96); a lone cluster keeps every feature its script needs.
fn batch_font(style: &TextStyle, ascii: bool) -> Font {
    let weight = if style.bold {
        TERMINAL_BOLD_WEIGHT
    } else {
        typo::MONO_TERM.weight
    };
    Font {
        family: font::MONO.into(),
        features: if ascii {
            FontFeatures::disable_ligatures()
        } else {
            FontFeatures::default()
        },
        fallbacks: None,
        weight: FontWeight(f32::from(weight)),
        style: if style.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
    }
}

#[cfg(test)]
#[path = "cell_text_tests.rs"]
mod tests;
