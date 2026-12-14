//! Token-backed text, glyph, and layout helpers.

use gpui::{
    BoxShadow, Div, ElementId, FontWeight, ParentElement, Rgba, SharedString, StyleRefinement,
    Styled, div, px,
};

use crate::describe::glyph::{Glyph, GlyphShape};
use crate::tokens::{TypeStyle, color, icon, space, typo};

// TBD: tokens.json has no hairline border width token, although
// docs/design-system/tokens.md and components.md specify 1px borders
// everywhere. Add one through the design-change process; do not invent it here.
/// Hairline divider width, in points.
pub(crate) const HAIRLINE: f32 = 1.0;

/// Text in a generated type style.
///
/// TBD: GPUI 0.3 styles expose no letter spacing, so `tracking_em` is not drawn.
pub(crate) fn typed(value: impl Into<SharedString>, style: TypeStyle, hue: Rgba) -> Div {
    let value: SharedString = value.into();
    let value = if style.upper {
        SharedString::from(value.to_uppercase())
    } else {
        value
    };
    div()
        .font_family(style.family)
        .text_size(px(style.size))
        .line_height(px(style.line))
        .font_weight(FontWeight(f32::from(style.weight)))
        .text_color(hue)
        .child(value)
}

/// Body text in `hue`.
pub(crate) fn body(value: impl Into<SharedString>, hue: Rgba) -> Div {
    typed(value, typo::BODY, hue)
}

/// Body text in `hue` with an explicit weight, for component variants.
pub(crate) fn body_weight(value: impl Into<SharedString>, hue: Rgba, weight: u16) -> Div {
    typed(
        value,
        TypeStyle {
            weight,
            ..typo::BODY
        },
        hue,
    )
}

/// Monospace metadata text.
pub(crate) fn meta(value: impl Into<SharedString>) -> Div {
    typed(value, typo::MONO_META, color::FG_DIM)
}

/// Uppercase section label.
pub(crate) fn label(value: impl Into<SharedString>) -> Div {
    typed(value, typo::LABEL, color::FG_MUTED)
}

/// Horizontal centered row.
pub(crate) fn hrow(gap: f32) -> Div {
    div().flex().flex_row().items_center().gap(px(gap))
}

/// Element id of a scoped interactive element.
pub(crate) fn element_id(scope: impl Into<SharedString>) -> ElementId {
    ElementId::Name(scope.into())
}

/// `focus.pane` ring of components.md: a 1px inset `accent` ring, no glow.
pub(crate) fn focus_ring(style: StyleRefinement) -> StyleRefinement {
    style.shadow(vec![
        BoxShadow::new(px(0.0), px(0.0), color::ACCENT.into())
            .spread_radius(px(HAIRLINE))
            .inset(),
    ])
}

/// State glyph: a drawn shape in its hue, so the state never rests on hue alone.
///
/// TBD: glyph geometry has no token; shapes sit on the `sp/*` grid and rings
/// use the `icon/stroke` width.
pub(crate) fn glyph(glyph: Glyph) -> Div {
    let mark = div().flex_none();
    match glyph.shape {
        GlyphShape::Dot => mark.size(px(space::SP_2)).rounded_full().bg(glyph.hue),
        GlyphShape::Ring => ring(mark, glyph.hue),
        GlyphShape::DimRing => ring(mark, glyph.hue).border_dashed(),
        GlyphShape::Bar => mark.w(px(space::SP_1)).h(px(space::SP_3)).bg(glyph.hue),
        GlyphShape::Square => mark.size(px(space::SP_2)).bg(glyph.hue),
    }
}

fn ring(mark: Div, hue: Rgba) -> Div {
    mark.size(px(space::SP_2))
        .rounded_full()
        .border(px(icon::STROKE))
        .border_color(hue)
}
