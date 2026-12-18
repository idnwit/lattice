//! Token-backed text, glyph, and layout helpers.

use gpui::{
    BoxShadow, Div, ElementId, FontWeight, ParentElement, Rgba, SharedString, StyleRefinement,
    Styled, div, px,
};

use lattice_deck_model::{LinkPath, LinkState};

use crate::describe::glyph::{Glyph, GlyphShape};
use crate::tokens::{TypeStyle, color, focus, icon, shadow, space, typo};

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

/// Link path + latency copy for Worker card and Settings link chip.
pub(crate) fn link_latency_label(link: &LinkState) -> String {
    match link {
        LinkState::Connected { path, rtt_ms } => {
            let kind = match path {
                LinkPath::Direct => "direct",
                LinkPath::Relay { .. } => "relay",
            };
            format!("{kind} · {rtt_ms}ms")
        }
        LinkState::Stalled { path } => match path {
            LinkPath::Direct => "stalled · direct".to_owned(),
            LinkPath::Relay { .. } => "stalled · relay".to_owned(),
        },
        LinkState::Connecting => "connecting".to_owned(),
        LinkState::Offline { .. } => "offline".to_owned(),
        LinkState::Asleep => "asleep".to_owned(),
    }
}

/// Horizontal centered row.
pub(crate) fn hrow(gap: f32) -> Div {
    div().flex().flex_row().items_center().gap(px(gap))
}

/// Element id of a scoped interactive element.
pub(crate) fn element_id(scope: impl Into<SharedString>) -> ElementId {
    ElementId::Name(scope.into())
}

/// `focus.pane` ring shadow (`inset 0 0 0 1px {accent}`).
pub(crate) fn focus_pane_shadow() -> BoxShadow {
    BoxShadow::new(px(0.0), px(0.0), color::ACCENT.into())
        .spread_radius(px(focus::PANE_WIDTH))
        .inset()
}

/// `focus.pane` ring of components.md: a 1px inset `accent` ring, no glow.
pub(crate) fn focus_ring(style: StyleRefinement) -> StyleRefinement {
    style.shadow(vec![focus_pane_shadow()])
}

/// Overlay drop shadow (`shadow.overlay` in `tokens.json`).
pub(crate) fn overlay_shadow() -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(
            px(shadow::OVERLAY.offset_x),
            px(shadow::OVERLAY.offset_y),
            shadow::OVERLAY.color.into(),
        )
        .blur_radius(px(shadow::OVERLAY.blur_radius)),
    ]
}

/// Backdrop scrim color for modal overlays (`color.scrim` in `tokens.json`).
pub(crate) fn overlay_scrim() -> Rgba {
    color::SCRIM
}

/// `focus/tab` mark: `inset 0 {focus::TAB_WIDTH}px 0 {accent}`.
fn focus_tab_shadow() -> BoxShadow {
    BoxShadow::new(px(0.0), px(focus::TAB_WIDTH), color::ACCENT.into()).inset()
}

/// `focus/tab` focus style for tab rows (components.md › Interaction states).
pub(crate) fn focus_tab(style: StyleRefinement) -> StyleRefinement {
    style.shadow(vec![focus_tab_shadow()])
}

/// `focus/row` mark: `inset {focus::ROW_WIDTH}px 0 0 {accent}`.
fn focus_row_shadow() -> BoxShadow {
    BoxShadow::new(px(focus::ROW_WIDTH), px(0.0), color::ACCENT.into()).inset()
}

/// `focus/row` focus style for session rows (components.md › Interaction states).
pub(crate) fn focus_row(style: StyleRefinement) -> StyleRefinement {
    style.shadow(vec![focus_row_shadow()])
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_tab_and_row_marks_use_their_focus_tokens() {
        let tab = focus_tab_shadow();
        assert!(tab.inset, "case=tab-inset");
        assert_eq!(tab.offset.x, px(0.0), "case=tab-offset-x");
        assert_eq!(tab.offset.y, px(focus::TAB_WIDTH), "case=tab-offset-y");
        assert_eq!(tab.blur_radius, px(0.0), "case=tab-no-blur");
        assert_eq!(tab.spread_radius, px(0.0), "case=tab-no-spread");
        assert_eq!(tab.color, color::ACCENT.into(), "case=tab-accent");

        let row = focus_row_shadow();
        assert!(row.inset, "case=row-inset");
        assert_eq!(row.offset.x, px(focus::ROW_WIDTH), "case=row-offset-x");
        assert_eq!(row.offset.y, px(0.0), "case=row-offset-y");
        assert_eq!(row.blur_radius, px(0.0), "case=row-no-blur");
        assert_eq!(row.spread_radius, px(0.0), "case=row-no-spread");
        assert_eq!(row.color, color::ACCENT.into(), "case=row-accent");
    }
}
