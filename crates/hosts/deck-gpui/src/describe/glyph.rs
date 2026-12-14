//! State glyphs: shape and hue together, never hue alone (FB-19).

use gpui::Rgba;
use lattice_deck_model::LinkMark;

use crate::tokens::{color, state};

/// Glyph shape of `docs/specs/ui/03-feedback.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GlyphShape {
    /// Filled dot.
    Dot,
    /// Hollow ring.
    Ring,
    /// Vertical bar.
    Bar,
    /// Error square.
    Square,
    /// Hollow dim ring, drawn dashed to stay distinct from `Ring`.
    DimRing,
}

/// One state glyph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Glyph {
    /// Shape.
    pub(crate) shape: GlyphShape,
    /// Hue token value.
    pub(crate) hue: Rgba,
}

/// Link glyph of the FB connection-state table.
pub(crate) fn link_glyph(mark: LinkMark) -> Glyph {
    let (shape, hue) = match mark {
        LinkMark::FilledDot => (GlyphShape::Dot, color::STATUS_LIVE),
        LinkMark::HollowRing => (GlyphShape::Ring, color::STATUS_LIVE),
        LinkMark::Bar => (GlyphShape::Bar, color::STATUS_WAIT),
        LinkMark::ErrorSquare => (GlyphShape::Square, color::STATUS_ALERT),
        LinkMark::DimRing => (GlyphShape::DimRing, state::OFFLINE),
    };
    Glyph { shape, hue }
}

/// Error square of a failed pane header (components.md › Pane header).
pub(crate) fn failed_glyph() -> Glyph {
    Glyph {
        shape: GlyphShape::Square,
        hue: state::ERROR,
    }
}

/// Waiting bar in the `waiting` state token (patterns.md › Inline action result).
pub(crate) fn waiting_glyph() -> Glyph {
    Glyph {
        shape: GlyphShape::Bar,
        hue: state::WAITING,
    }
}

/// Error square of a not-delivered notice.
pub(crate) fn alert_glyph() -> Glyph {
    link_glyph(LinkMark::ErrorSquare)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_link_mark_has_a_distinct_shape() {
        let marks = [
            LinkMark::FilledDot,
            LinkMark::HollowRing,
            LinkMark::Bar,
            LinkMark::ErrorSquare,
            LinkMark::DimRing,
        ];
        let shapes: Vec<_> = marks.iter().map(|mark| link_glyph(*mark).shape).collect();
        for (index, shape) in shapes.iter().enumerate() {
            assert!(
                !shapes[..index].contains(shape),
                "case={:?}: shape repeats, so hue alone would carry the state",
                marks[index]
            );
        }
    }

    #[test]
    fn waiting_glyph_uses_the_waiting_state_token() {
        let glyph = waiting_glyph();
        assert_eq!(glyph.shape, GlyphShape::Bar);
        assert_eq!(glyph.hue, state::WAITING);
    }

    #[test]
    fn link_hues_follow_the_feedback_tokens() {
        let cases = [
            (LinkMark::FilledDot, color::STATUS_LIVE),
            (LinkMark::HollowRing, color::STATUS_LIVE),
            (LinkMark::Bar, color::STATUS_WAIT),
            (LinkMark::ErrorSquare, color::STATUS_ALERT),
            (LinkMark::DimRing, state::OFFLINE),
        ];
        for (mark, hue) in cases {
            assert_eq!(link_glyph(mark).hue, hue, "case={mark:?}");
        }
    }
}
