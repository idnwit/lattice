//! Token-backed button variants of `docs/design-system/components.md`.

use gpui::{
    Div, InteractiveElement, ParentElement, Role, Stateful, StatefulInteractiveElement, Styled,
    div, px,
};

use crate::render::Ui;
use crate::render::style::{body_weight, element_id, focus_ring};
use crate::tokens::{color, opacity, radius, space, typo};

// TBD: components.md fixes the primary label weight at 600, but tokens.json
// has no weight tokens besides the type styles. Keep the value here until the
// design system owns it.
/// Primary button label weight (components.md › Button).
const PRIMARY_WEIGHT: u16 = 600;
/// Button variants of `docs/design-system/components.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ButtonVariant {
    /// Accent fill, accent ink text, one per surface.
    Primary,
    /// Transparent fill with muted text.
    Ghost,
}

/// Shared button chrome: id, debug selector, size, variant states, and focus.
///
/// A disabled button is dimmed and not focusable; callers show the inline
/// disabled reason beside it (patterns.md › Inline disabled reason). The
/// caller attaches the click listener so the action can read device-local
/// draft state.
pub(crate) fn styled_button(
    selector: &'static str,
    text: &'static str,
    variant: ButtonVariant,
    height: f32,
    enabled: bool,
    ui: &mut Ui,
) -> Stateful<Div> {
    let focus = ui.inputs.tab_stop_handle(selector, ui.cx);
    let base = div()
        .id(element_id(selector))
        .debug_selector(|| selector.to_string())
        .role(Role::Button)
        .aria_label(text)
        .flex_none()
        .h(px(height))
        .px(px(space::SP_3))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::R_3))
        .child(button_label(text, variant));
    let styled = match variant {
        // Primary keeps its fill on hover and press; it shows focus only.
        ButtonVariant::Primary => base.bg(color::ACCENT),
        ButtonVariant::Ghost => base
            .hover(|style| style.bg(color::BG_2))
            .active(|style| style.bg(color::BG_4)),
    };
    if enabled {
        styled
            .track_focus(&focus)
            .focus(focus_ring)
            .cursor_pointer()
    } else {
        styled.opacity(opacity::DISABLED_OPACITY)
    }
}

fn button_label(text: &'static str, variant: ButtonVariant) -> Div {
    match variant {
        ButtonVariant::Primary => body_weight(text, color::ACCENT_INK, PRIMARY_WEIGHT),
        ButtonVariant::Ghost => body_weight(text, color::FG_MUTED, typo::BODY.weight),
    }
}
