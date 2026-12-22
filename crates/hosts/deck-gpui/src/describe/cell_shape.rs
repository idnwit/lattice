//! Box-drawing and block characters as shapes of one cell (VT-62, VT-63).
//!
//! A shape says what a character draws; `cell_geometry` turns it into device
//! pixel primitives for one cell box.

/// Stroke weight of one arm of a line character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Weight {
    /// No arm.
    None,
    /// One light stroke.
    Light,
    /// One heavy stroke.
    Heavy,
    /// Two light strokes separated by one light width.
    Double,
}

/// A filled rectangle in eighths of the cell, from the top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Eighths {
    /// Left edge.
    pub(crate) x0: u8,
    /// Top edge.
    pub(crate) y0: u8,
    /// Right edge.
    pub(crate) x1: u8,
    /// Bottom edge.
    pub(crate) y1: u8,
}

/// What one box-drawing or block character draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shape {
    /// Straight arms from the center, in up, right, down, left order.
    Arms([Weight; 4]),
    /// A dashed line through the cell.
    Dash {
        /// Runs top to bottom instead of left to right.
        vertical: bool,
        /// Light or heavy.
        weight: Weight,
        /// Dashes per cell.
        count: u8,
    },
    /// A light rounded corner joining one vertical and one horizontal edge.
    Arc {
        /// Meets the bottom edge instead of the top edge.
        down: bool,
        /// Meets the right edge instead of the left edge.
        right: bool,
    },
    /// Light corner-to-corner lines.
    Diagonal {
        /// Bottom-left to top-right.
        rising: bool,
        /// Top-left to bottom-right.
        falling: bool,
    },
    /// Solid block elements.
    Blocks(&'static [Eighths]),
    /// The whole cell at this opacity of the run tone (VT-63).
    Shade(f32),
}

impl Shape {
    /// Opacity multiplier of the run tone.
    pub(crate) fn opacity(self) -> f32 {
        match self {
            Self::Shade(opacity) => opacity,
            _ => 1.0,
        }
    }
}

/// The shape of a cell cluster, or `None` when the font draws it.
pub(crate) fn cell_shape(text: &str) -> Option<Shape> {
    let mut chars = text.chars();
    let (ch, None) = (chars.next()?, chars.next()) else {
        return None;
    };
    let code = u32::from(ch);
    match code {
        0x2504..=0x250B => Some(dash(code - 0x2504, 3 + ((code - 0x2504) / 4) as u8)),
        0x254C..=0x254F => Some(dash(code - 0x254C, 2)),
        0x256D..=0x2570 => Some(Shape::Arc {
            down: code <= 0x256E,
            right: code == 0x256D || code == 0x2570,
        }),
        0x2571..=0x2573 => Some(Shape::Diagonal {
            rising: code != 0x2572,
            falling: code != 0x2571,
        }),
        0x2500..=0x257F => ARMS
            .get((code - 0x2500) as usize)
            .map(|arms| arms_shape(arms)),
        0x2591..=0x2593 => Some(Shape::Shade((code - 0x2590) as f32 * SHADE_STEP)),
        0x2580..=0x259F => BLOCKS
            .iter()
            .find(|(block, _)| *block == ch)
            .map(|(_, rects)| Shape::Blocks(rects)),
        _ => None,
    }
}

/// Dash shapes come in light/heavy, horizontal/vertical order.
fn dash(index: u32, count: u8) -> Shape {
    Shape::Dash {
        vertical: index % 4 >= 2,
        weight: if index.is_multiple_of(2) {
            Weight::Light
        } else {
            Weight::Heavy
        },
        count,
    }
}

fn arms_shape(arms: &[u8; 4]) -> Shape {
    Shape::Arms(arms.map(|arm| match arm {
        b'l' => Weight::Light,
        b'h' => Weight::Heavy,
        b'd' => Weight::Double,
        _ => Weight::None,
    }))
}

/// Arms of U+2500–U+257F in up, right, down, left order: `l` light, `h`
/// heavy, `d` double. Dashes, arcs, and diagonals are matched before the table.
#[rustfmt::skip]
const ARMS: [&[u8; 4]; 128] = [
    b".l.l", b".h.h", b"l.l.", b"h.h.", b"....", b"....", b"....", b"....", // U+2500
    b"....", b"....", b"....", b"....", b".ll.", b".hl.", b".lh.", b".hh.", // U+2508
    b"..ll", b"..lh", b"..hl", b"..hh", b"ll..", b"lh..", b"hl..", b"hh..", // U+2510
    b"l..l", b"l..h", b"h..l", b"h..h", b"lll.", b"lhl.", b"hll.", b"llh.", // U+2518
    b"hlh.", b"hhl.", b"lhh.", b"hhh.", b"l.ll", b"l.lh", b"h.ll", b"l.hl", // U+2520
    b"h.hl", b"h.lh", b"l.hh", b"h.hh", b".lll", b".llh", b".hll", b".hlh", // U+2528
    b".lhl", b".lhh", b".hhl", b".hhh", b"ll.l", b"ll.h", b"lh.l", b"lh.h", // U+2530
    b"hl.l", b"hl.h", b"hh.l", b"hh.h", b"llll", b"lllh", b"lhll", b"lhlh", // U+2538
    b"hlll", b"llhl", b"hlhl", b"hllh", b"hhll", b"llhh", b"lhhl", b"hhlh", // U+2540
    b"lhhh", b"hlhh", b"hhhl", b"hhhh", b"....", b"....", b"....", b"....", // U+2548
    b".d.d", b"d.d.", b".dl.", b".ld.", b".dd.", b"..ld", b"..dl", b"..dd", // U+2550
    b"ld..", b"dl..", b"dd..", b"l..d", b"d..l", b"d..d", b"ldl.", b"dld.", // U+2558
    b"ddd.", b"l.ld", b"d.dl", b"d.dd", b".dld", b".ldl", b".ddd", b"ld.d", // U+2560
    b"dl.l", b"dd.d", b"ldld", b"dldl", b"dddd", b"....", b"....", b"....", // U+2568
    b"....", b"....", b"....", b"....", b"...l", b"l...", b".l..", b"..l.", // U+2570
    b"...h", b"h...", b".h..", b"..h.", b".h.l", b"l.h.", b".l.h", b"h.l.", // U+2578
];

/// Opacity step between the three shades (VT-63).
const SHADE_STEP: f32 = 0.25;

const fn eighths(x0: u8, y0: u8, x1: u8, y1: u8) -> Eighths {
    Eighths { x0, y0, x1, y1 }
}

const UPPER_LEFT: Eighths = eighths(0, 0, 4, 4);
const UPPER_RIGHT: Eighths = eighths(4, 0, 8, 4);
const LOWER_LEFT: Eighths = eighths(0, 4, 4, 8);
const LOWER_RIGHT: Eighths = eighths(4, 4, 8, 8);

/// Solid block elements of U+2580–U+259F.
const BLOCKS: [(char, &[Eighths]); 29] = [
    ('▀', &[eighths(0, 0, 8, 4)]),
    ('▁', &[eighths(0, 7, 8, 8)]),
    ('▂', &[eighths(0, 6, 8, 8)]),
    ('▃', &[eighths(0, 5, 8, 8)]),
    ('▄', &[eighths(0, 4, 8, 8)]),
    ('▅', &[eighths(0, 3, 8, 8)]),
    ('▆', &[eighths(0, 2, 8, 8)]),
    ('▇', &[eighths(0, 1, 8, 8)]),
    ('█', &[eighths(0, 0, 8, 8)]),
    ('▉', &[eighths(0, 0, 7, 8)]),
    ('▊', &[eighths(0, 0, 6, 8)]),
    ('▋', &[eighths(0, 0, 5, 8)]),
    ('▌', &[eighths(0, 0, 4, 8)]),
    ('▍', &[eighths(0, 0, 3, 8)]),
    ('▎', &[eighths(0, 0, 2, 8)]),
    ('▏', &[eighths(0, 0, 1, 8)]),
    ('▐', &[eighths(4, 0, 8, 8)]),
    ('▔', &[eighths(0, 0, 8, 1)]),
    ('▕', &[eighths(7, 0, 8, 8)]),
    ('▖', &[LOWER_LEFT]),
    ('▗', &[LOWER_RIGHT]),
    ('▘', &[UPPER_LEFT]),
    ('▙', &[UPPER_LEFT, LOWER_LEFT, LOWER_RIGHT]),
    ('▚', &[UPPER_LEFT, LOWER_RIGHT]),
    ('▛', &[UPPER_LEFT, UPPER_RIGHT, LOWER_LEFT]),
    ('▜', &[UPPER_LEFT, UPPER_RIGHT, LOWER_RIGHT]),
    ('▝', &[UPPER_RIGHT]),
    ('▞', &[UPPER_RIGHT, LOWER_LEFT]),
    ('▟', &[UPPER_RIGHT, LOWER_LEFT, LOWER_RIGHT]),
];

#[cfg(test)]
#[path = "cell_shape_tests.rs"]
mod tests;
