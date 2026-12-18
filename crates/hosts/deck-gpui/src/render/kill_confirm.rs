//! Explicit confirmation dialog for `⌘⇧W` force-kill tab (`WS-19`).

use gpui::{
    ClickEvent, Div, InteractiveElement, KeyDownEvent, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::describe::glyph::failed_glyph;
use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::style::{
    body, element_id, focus_ring, glyph, hrow, meta, overlay_scrim, overlay_shadow, typed,
};
use crate::tokens::{color, layout, radius, row, space, typo};
use crate::view::kill_confirm::KillTabConfirm;

const HAIRLINE: f32 = layout::HAIRLINE;
// TBD: components.md › Key / chord specifies 1×6px padding and a 2px bottom
// border; neither has a tokens.json width token.
const KBD_PAD_X: f32 = 6.0;
const KBD_BOTTOM_BORDER: f32 = 2.0;

/// Device-local focus scope of the confirmation overlay.
pub(crate) const OVERLAY_SCOPE: &str = "chrome/kill-tab/overlay";
/// Debug selector of the confirmation overlay.
pub(crate) const OVERLAY_SELECTOR: &str = "chrome:kill-tab-overlay";
/// Focus scope and debug selector of the dialog close chip.
pub(crate) const CLOSE_SCOPE: &str = "chrome:kill-tab-close";
/// Focus scope and debug selector of the Cancel button.
pub(crate) const CANCEL_SCOPE: &str = "chrome:kill-tab-cancel";
/// Focus scope and debug selector of the destructive Force kill button.
pub(crate) const CONFIRM_SCOPE: &str = "chrome:kill-tab-confirm";

/// Centered confirmation overlay for `⌘⇧W`, or nothing when closed (`WS-19`).
pub(crate) fn overlay(ui: &mut Ui) -> Option<Stateful<Div>> {
    let confirm = ui.kill_tab_confirm?;
    let focus = ui.inputs.focus_handle(OVERLAY_SCOPE, ui.cx);
    Some(
        div()
            .id(element_id(OVERLAY_SCOPE))
            .debug_selector(|| OVERLAY_SELECTOR.to_string())
            .role(Role::Dialog)
            .aria_label("Force kill tab?")
            .track_focus(&focus)
            .absolute()
            .inset_0()
            .bg(overlay_scrim())
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .on_key_down(ui.cx.listener(|view, event: &KeyDownEvent, window, cx| {
                view.key_down_kill_tab_overlay(event, window, cx);
            }))
            .child(dialog_shell(confirm, ui)),
    )
}

fn dialog_shell(confirm: &KillTabConfirm, ui: &mut Ui) -> Div {
    let header = hrow(space::SP_2)
        .flex_none()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .child(glyph(failed_glyph()))
        .child(typed("Force kill tab?", typo::HEADING, color::FG))
        .child(div().flex_1())
        .child(close_chip(ui));
    let pane_noun = if confirm.pane_count == 1 {
        "pane"
    } else {
        "panes"
    };
    let copy = div()
        .flex()
        .flex_col()
        .gap(px(space::SP_2))
        .px(px(space::SP_3))
        .py(px(space::SP_3))
        .child(body(
            format!("Force kill tab \"{}\"?", confirm.tab_title),
            color::FG,
        ))
        .child(meta(format!(
            "{} {pane_noun} in this tab will be terminated.",
            confirm.pane_count
        )));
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
        .child(header)
        .child(div().flex_none().h(px(HAIRLINE)).bg(color::LINE))
        .child(copy)
        .child(dialog_actions(ui))
}

fn dialog_actions(ui: &mut Ui) -> Div {
    hrow(space::SP_2)
        .flex_none()
        .justify_end()
        .px(px(space::SP_3))
        .pb(px(space::SP_3))
        .child(
            styled_button(
                CANCEL_SCOPE,
                "Cancel",
                ButtonVariant::Ghost,
                row::ROW_SM,
                true,
                ui,
            )
            .on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
                view.cancel_kill_tab_confirm(cx);
            })),
        )
        .child(
            styled_button(
                CONFIRM_SCOPE,
                "Force kill",
                ButtonVariant::Danger,
                row::ROW_SM,
                true,
                ui,
            )
            .on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
                view.confirm_kill_tab(cx);
            })),
        )
}

fn close_chip(ui: &mut Ui) -> Stateful<Div> {
    let focus = ui.inputs.tab_stop_handle(CLOSE_SCOPE, ui.cx);
    div()
        .id(element_id(CLOSE_SCOPE))
        .debug_selector(|| CLOSE_SCOPE.to_string())
        .role(Role::Button)
        .aria_label("Cancel")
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
        .on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
            view.cancel_kill_tab_confirm(cx);
        }))
        .child(typed("Esc", typo::MONO_META, color::FG_MUTED))
}
