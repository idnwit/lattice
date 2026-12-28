use std::sync::Arc;

use gpui::{Empty, GlyphId, HeadlessAppContext, Rgba, size};

use super::*;
use crate::describe::terminal::cell_metrics;

/// Sequences the bundled font joins when ligatures are on.
const LIGATURE_TEXT: &str = "-> --> => ==> == === != !== <= >= <=> <!-- |> :: www // /* */ && ||";

/// The font size of the shaping tests.
const SIZE: Pixels = px(13.0);

/// Runs `check` in a window that shapes with the bundled fonts.
fn with_fonts(check: impl FnOnce(&Window)) {
    let text = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("sans-serif"));
    let mut cx = HeadlessAppContext::with_platform(text, Arc::new(()), || Ok(None));
    cx.update(|cx| crate::fonts::register_fonts(cx.text_system()).expect("bundled fonts load"));
    let window = cx
        .open_window(size(px(100.0), px(100.0)), |_, cx| {
            gpui::AppContext::new(cx, |_| Empty)
        })
        .expect("headless window opens");
    let checked = cx.update_window(window.into(), |_, window, _| check(window));
    checked.expect("window is open");
}

/// Glyph id and byte index of every glyph of `text` in `font`.
fn glyphs(window: &Window, text: &str, font: &Font) -> Vec<(GlyphId, usize)> {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let text = SharedString::from(text.to_owned());
    let line = window.text_system().shape_line(text, SIZE, &[run], None);
    let glyphs = line.runs.iter().flat_map(|run| &run.glyphs);
    glyphs.map(|glyph| (glyph.id, glyph.index)).collect()
}

/// Every pair of printable ASCII characters next to each other.
fn ascii_pairs() -> String {
    let printable = || (b' '..=b'~').map(char::from);
    printable()
        .flat_map(|left| printable().flat_map(move |right| [left, right]))
        .collect()
}

#[test]
fn vt96_a_batch_shapes_to_the_glyph_of_each_cell_alone() {
    with_fonts(|window| {
        for (bold, italic) in [(false, false), (true, false), (false, true), (true, true)] {
            let style = TextStyle {
                color: Rgba::default(),
                bold,
                italic,
                underline: false,
            };
            let alone = batch_font(&style, false);
            let batch = batch_font(&style, true);
            for text in [LIGATURE_TEXT, &ascii_pairs()] {
                let want: Vec<_> = text
                    .char_indices()
                    .map(|(index, ch)| {
                        let single = glyphs(window, &ch.to_string(), &alone);
                        assert_eq!(single.len(), 1, "case={ch:?}");
                        (single[0].0, index)
                    })
                    .collect();
                let got = glyphs(window, text, &batch);
                assert_eq!(got, want, "case=bold {bold} italic {italic}");
                if text == LIGATURE_TEXT {
                    assert_ne!(glyphs(window, text, &alone), want, "the text has ligatures");
                }
            }
        }
    });
}

/// Asserts that `edge` is the whole device pixel nearest to `exact`; either
/// neighbour is right for a midpoint.
fn assert_snapped(edge: f32, exact: f32, case: &str) {
    assert!((edge - edge.round()).abs() < 0.01, "{case} edge {edge}");
    let off = (edge.round() - exact).abs();
    assert!(off < 0.501, "{case} edge {edge} exact {exact}");
}

/// Expected positions come from whole numbers: a cell is 6/10 by 20/13 of the
/// font size, and `halves` is the scale factor times two.
#[test]
fn vt95_each_glyph_is_placed_and_clipped_by_its_own_cell() {
    const ROW: u32 = 3;
    const COL: u32 = 5;
    /// Grid origin in device pixels.
    const ORIGIN: (f32, f32) = (302.0, 73.0);
    let batch = TextBatch {
        row: ROW,
        col: COL,
        width: 40,
        text: "W".repeat(40),
        style: TextStyle {
            color: Rgba::default(),
            bold: false,
            italic: false,
            underline: false,
        },
    };
    let check = |window: &Window, font_size: u32, halves: u32| {
        let scale = halves as f32 / 2.0;
        let cell = cell_metrics(font_size);
        let metrics = TextMetrics {
            font_size: font_size as f32,
            cell_w: cell.cell_w,
            cell_h: cell.cell_h,
        };
        let origin = point(px(ORIGIN.0 / scale), px(ORIGIN.1 / scale));
        let grid = TextGrid::new(origin, metrics, scale);
        let text = SharedString::from(batch.text.clone());
        let line = window
            .text_system()
            .shape_line(text, grid.font_size, &[text_run(&batch)], None);
        let placed: Vec<_> = grid.place(&batch, &line).collect();
        assert_eq!(placed.len(), 40, "one glyph per cell");
        let x = |col| ORIGIN.0 + (col * 6 * font_size * halves) as f32 / 20.0;
        let height = |rows| (rows * 20 * font_size * halves) as f32 / 26.0;
        let (ascent, descent) = (line.ascent.as_f32() * scale, line.descent.as_f32() * scale);
        let baseline = (height(1).round() - ascent - descent) / 2.0 + ascent;
        for (col, glyph) in (COL..).zip(&placed) {
            let case = format!("case=size {font_size} scale {scale} col {col}");
            let device = |edge: Pixels| edge.as_f32() * scale;
            let clip = glyph.clip;
            assert_snapped(device(glyph.origin.x), x(col), &case);
            assert_snapped(device(clip.left()), x(col), &case);
            assert_snapped(device(clip.right()), x(col + 1), &case);
            assert_snapped(device(clip.top()), ORIGIN.1 + height(ROW), &case);
            assert_snapped(device(clip.bottom()), ORIGIN.1 + height(ROW + 1), &case);
            let below = device(glyph.origin.y - clip.top());
            assert!((below - baseline).abs() < 0.01, "{case} baseline {below}");
            assert_eq!(glyph.origin.x, clip.left(), "{case}");
        }
        for two in placed.windows(2) {
            let gap = (two[1].clip.left() - two[0].clip.right()).as_f32();
            assert!(gap.abs() < 0.01, "case=size {font_size} scale {scale}");
        }
    };
    with_fonts(|window| {
        for halves in [2, 3, 4] {
            for font_size in 8..=32 {
                check(window, font_size, halves);
            }
        }
    });
}
