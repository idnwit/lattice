//! Shared modal dialog primitives for rename and confirmation overlays.

use gpui::{
    App, ClickEvent, Div, InteractiveElement, KeyDownEvent, MouseButton, ParentElement, Role,
    Stateful, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::describe::add_worker::DialogStatus;
use crate::render::Ui;
use crate::render::style::{
    element_id, focus_ring, glyph, hrow, meta, overlay_scrim, overlay_shadow, typed,
};
use crate::tokens::{color, layout, radius, space, state, typo};

const HAIRLINE: f32 = layout::HAIRLINE;
// TBD: components.md › Key / chord specifies 1×6px padding and a 2px bottom
// border; neither has a tokens.json width token.
pub(crate) const KBD_PAD_X: f32 = 6.0;
pub(crate) const KBD_BOTTOM_BORDER: f32 = 2.0;

/// Spec for [`modal_overlay`].
pub(crate) struct OverlaySpec {
    pub(crate) scope: &'static str,
    pub(crate) selector: &'static str,
    pub(crate) backdrop_scope: &'static str,
    pub(crate) backdrop_selector: &'static str,
    pub(crate) aria_label: &'static str,
}

/// Centered occluding modal overlay with an explicit clickable backdrop.
pub(crate) fn modal_overlay(
    spec: OverlaySpec,
    on_backdrop_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_key_down: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    card: Div,
    ui: &mut Ui,
) -> Stateful<Div> {
    let focus = ui.inputs.focus_handle(spec.scope, ui.cx);
    let backdrop = div()
        .id(element_id(spec.backdrop_scope))
        .debug_selector(move || spec.backdrop_selector.to_string())
        .absolute()
        .inset_0()
        .bg(overlay_scrim())
        .on_click(on_backdrop_click);
    let card = card
        .relative()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    div()
        .id(element_id(spec.scope))
        .debug_selector(move || spec.selector.to_string())
        .role(Role::Dialog)
        .aria_label(spec.aria_label)
        .track_focus(&focus)
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .on_key_down(on_key_down)
        .child(backdrop)
        .child(card)
}

/// Standard modal card shell (`480px`, `bg/1`, `line/strong`, `r/6`, `shadow.overlay`).
pub(crate) fn modal_card() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(layout::DIALOG_WIDTH))
        .bg(color::BG_1)
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .rounded(px(radius::R_6))
        .shadow(overlay_shadow())
}

/// Header `Esc` kbd close chip (`components.md › Key / chord`).
pub(crate) fn close_chip(
    scope: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ui: &mut Ui,
) -> Stateful<Div> {
    let focus = ui.inputs.tab_stop_handle(scope, ui.cx);
    div()
        .id(element_id(scope))
        .debug_selector(move || scope.to_string())
        .role(Role::Button)
        .aria_label("Close")
        .track_focus(&focus)
        .focus(focus_ring)
        .flex_none()
        .px(px(KBD_PAD_X))
        .py(px(HAIRLINE))
        .rounded(px(radius::R_3))
        .bg(color::BG_2)
        .border(px(HAIRLINE))
        .border_b(px(KBD_BOTTOM_BORDER))
        .border_color(color::LINE_STRONG)
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_3))
        .active(|style| style.bg(color::BG_4))
        .on_click(on_click)
        .child(typed("Esc", typo::MONO_META, color::FG_MUTED))
}

/// Inline waiting or error status row with state glyph + mono meta copy.
pub(crate) fn status_row(
    selector: &'static str,
    glyph_selector: &'static str,
    status: &DialogStatus,
) -> Stateful<Div> {
    let text = if status.failed {
        typed(status.copy.clone(), typo::MONO_META, state::ERROR)
    } else {
        meta(status.copy.clone())
    };
    hrow(space::SP_2)
        .id(element_id(selector))
        .debug_selector(move || selector.to_string())
        .role(if status.failed {
            Role::Alert
        } else {
            Role::Status
        })
        .aria_label(status.copy.clone())
        .flex_none()
        .px(px(space::SP_3))
        .pb(px(space::SP_2))
        .child(
            div()
                .id(element_id(glyph_selector))
                .debug_selector(move || glyph_selector.to_string())
                .flex_none()
                .child(glyph(status.glyph)),
        )
        .child(text)
}
