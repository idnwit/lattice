//! Token-backed text and layout helpers shared by chrome and the generic interpreter.

use nsh_core::prelude::*;

use crate::tokens::{TypeStyle, color, focus, typo};

// TBD: tokens.json has no hairline border width token, although
// docs/design-system/tokens.md and components.md specify 1px borders
// everywhere. Add one through the design-change process; do not invent it here.
/// Hairline divider width used by the shell chrome, in points.
pub(crate) const HAIRLINE: f32 = 1.0;

/// Width of the selected worker-rail entry's left mark: the `focus/row` token
/// (components.md: 2px left bar on the active rail entry).
pub(crate) const FOCUS_BAR: f32 = focus::ROW_WIDTH;

/// Applies a generated type style.
pub(crate) fn typed<E: Styled + Element>(element: E, style: TypeStyle) -> E {
    element
        .font_family(style.family)
        .text_size(px(style.size))
        .line_height(px(style.line))
        .font_weight(FontWeight(style.weight))
        .when(style.tracking_em > 0.0, |element| {
            element.letter_spacing(px(style.size * style.tracking_em))
        })
        .when(style.upper, Styled::uppercase)
}

/// Body text in `color`.
pub(crate) fn body(value: impl Into<SharedString>, color: Rgba) -> Text {
    typed(text(value.into()), typo::BODY).text_color(color)
}

/// Compact monospace metadata text.
pub(crate) fn meta(value: impl Into<SharedString>) -> Text {
    typed(text(value.into()), typo::MONO_META).text_color(color::FG_DIM)
}

/// Uppercase section label.
pub(crate) fn label(value: impl Into<SharedString>) -> Text {
    typed(text(value.into()), typo::LABEL).text_color(color::FG_MUTED)
}

/// Horizontal centered row.
pub(crate) fn hrow(gap: f32) -> View {
    view().flex_row().items_center().gap(px(gap))
}

/// Flexible spacer.
pub(crate) fn spacer() -> View {
    view().flex_1()
}
