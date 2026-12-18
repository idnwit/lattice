//! Token-backed button variants of `docs/design-system/components.md`.

use gpui::{
    Div, InteractiveElement, ParentElement, Role, SharedString, Stateful,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::render::Ui;
use crate::render::style::{body, body_weight, element_id, focus_ring};
use crate::tokens::{color, layout::HAIRLINE, opacity, radius, space, state, tint, typo};

// TBD: components.md fixes label weights at 600 (primary) and 500 (secondary),
// but tokens.json has no weight tokens besides the type styles. Keep these
// values here until the design system owns them.
/// Primary button label weight (components.md › Button).
const PRIMARY_WEIGHT: u16 = 600;
/// Secondary button label weight (components.md › Button).
const SECONDARY_WEIGHT: u16 = 500;

/// Button variants of `docs/design-system/components.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ButtonVariant {
    /// Accent fill, accent ink text, one per surface.
    Primary,
    /// Raised surface fill with `line/strong` border and primary text.
    Secondary,
    /// Transparent fill with muted text.
    Ghost,
    /// Danger fill, danger border, and error text for destructive confirmations.
    Danger,
}

/// Shared button chrome: id, debug selector, size, variant states, and focus.
///
/// A disabled button is dimmed and not focusable; callers show the inline
/// disabled reason beside it (patterns.md › Inline disabled reason). The
/// caller attaches the click listener so the action can read device-local
/// draft state.
pub(crate) fn styled_button(
    selector: impl Into<SharedString>,
    text: impl Into<SharedString>,
    variant: ButtonVariant,
    height: f32,
    enabled: bool,
    ui: &mut Ui,
) -> Stateful<Div> {
    let selector: SharedString = selector.into();
    styled_button_scoped(
        selector.clone(),
        selector,
        text,
        variant,
        height,
        enabled,
        ui,
    )
}

/// Shared button chrome with distinct focus `scope` and `selector` for tests.
pub(crate) fn styled_button_scoped(
    scope: impl Into<SharedString>,
    selector: impl Into<SharedString>,
    text: impl Into<SharedString>,
    variant: ButtonVariant,
    height: f32,
    enabled: bool,
    ui: &mut Ui,
) -> Stateful<Div> {
    let scope: SharedString = scope.into();
    let selector: SharedString = selector.into();
    let text: SharedString = text.into();
    let focus = ui.inputs.tab_stop_handle(scope.as_ref(), ui.cx);
    let base = div()
        .id(element_id(scope))
        .debug_selector(move || selector.to_string())
        .role(Role::Button)
        .aria_label(text.clone())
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
        ButtonVariant::Secondary => base
            .bg(color::BG_2)
            .border(px(HAIRLINE))
            .border_color(color::LINE_STRONG)
            .hover(|style| style.bg(color::BG_3))
            .active(|style| style.bg(color::BG_4)),
        ButtonVariant::Ghost => base
            .hover(|style| style.bg(color::BG_2))
            .active(|style| style.bg(color::BG_4)),
        // Danger keeps its fill on hover and press; it shows focus only.
        ButtonVariant::Danger => base
            .bg(tint::DANGER_BG)
            .border(px(HAIRLINE))
            .border_color(tint::DANGER_BORDER),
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

fn button_label(text: SharedString, variant: ButtonVariant) -> Div {
    match variant {
        ButtonVariant::Primary => body_weight(text, color::ACCENT_INK, PRIMARY_WEIGHT),
        ButtonVariant::Secondary => body_weight(text, color::FG, SECONDARY_WEIGHT),
        ButtonVariant::Ghost => body_weight(text, color::FG_MUTED, typo::BODY.weight),
        ButtonVariant::Danger => body(text, state::ERROR),
    }
}
