//! Device-local destructive confirmation dialog of
//! `docs/specs/ui/07-projects-actions.md`.

use gpui::{
    ClickEvent, Div, InteractiveElement, KeyDownEvent, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, div, px,
};
use lattice_deck_model::{DestructiveConfirmDialogFrame, DestructiveConfirmFrame};

use crate::describe::destructive_confirm::{
    DestructiveConfirmDesc, describe_destructive_confirm, dialog_status,
};
use crate::describe::glyph::failed_glyph;
use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::dialog::{OverlaySpec, close_chip, modal_card, modal_overlay, status_row};
use crate::render::style::{body, element_id, focus_ring, glyph, hrow, meta, typed};
use crate::tokens::{color, layout, opacity, radius, row, space, state, tint, typo};

const HAIRLINE: f32 = layout::HAIRLINE;

/// Device-local focus scope of the destructive confirmation overlay.
pub(crate) const OVERLAY_SCOPE: &str = "chrome/destructive/overlay";
/// Device-local scope of the destructive confirmation backdrop.
pub(crate) const BACKDROP_SCOPE: &str = "chrome/destructive/backdrop";
/// Debug selector of the destructive confirmation overlay.
pub(crate) const OVERLAY_SELECTOR: &str = "chrome:destructive-overlay";
/// Debug selector of the destructive confirmation backdrop.
pub(crate) const BACKDROP_SELECTOR: &str = "chrome:destructive-backdrop";
/// Focus scope and debug selector of the dialog close chip.
pub(crate) const CLOSE_SCOPE: &str = "chrome:destructive-close";
/// Focus scope and debug selector of the Cancel button.
pub(crate) const CANCEL_SCOPE: &str = "chrome:destructive-cancel";
/// Focus scope and debug selector of the destructive confirm button.
pub(crate) const CONFIRM_SCOPE: &str = "chrome:destructive-confirm";
/// Debug selector of the inline waiting/error status row.
pub(crate) const STATUS_SELECTOR: &str = "chrome:destructive-status";
/// Debug selector of the inline status glyph.
pub(crate) const STATUS_GLYPH_SELECTOR: &str = "chrome:destructive-status-glyph";

/// Centered destructive confirmation overlay, or nothing when closed.
pub(crate) fn overlay(frame: &DestructiveConfirmFrame, ui: &mut Ui) -> Option<Stateful<Div>> {
    let DestructiveConfirmFrame::Dialog(dialog) = frame else {
        return None;
    };
    let desc = describe_destructive_confirm(dialog);
    let card = dialog_shell(dialog, &desc, ui);
    Some(modal_overlay(
        OverlaySpec {
            scope: OVERLAY_SCOPE,
            selector: OVERLAY_SELECTOR,
            backdrop_scope: BACKDROP_SCOPE,
            backdrop_selector: BACKDROP_SELECTOR,
            aria_label: desc.title,
        },
        ui.cx.listener(|view, _: &ClickEvent, _, cx| {
            view.close_destructive_confirm(cx);
        }),
        ui.cx.listener(|view, event: &KeyDownEvent, window, cx| {
            view.key_down_destructive_confirm_overlay(event, window, cx);
        }),
        card,
        ui,
    ))
}

fn dialog_shell(
    dialog: &DestructiveConfirmDialogFrame,
    desc: &DestructiveConfirmDesc,
    ui: &mut Ui,
) -> Div {
    let close = close_chip(
        CLOSE_SCOPE,
        ui.cx.listener(|view, _: &ClickEvent, _, cx| {
            view.close_destructive_confirm(cx);
        }),
        ui,
    );
    let header = hrow(space::SP_2)
        .flex_none()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .child(glyph(failed_glyph()))
        .child(typed(desc.title, typo::HEADING, color::FG))
        .child(div().flex_1())
        .child(close);
    let copy = div()
        .id(element_id("chrome:destructive-copy"))
        .role(Role::Group)
        .aria_label(desc.prompt.clone())
        .flex()
        .flex_col()
        .gap(px(space::SP_2))
        .px(px(space::SP_3))
        .py(px(space::SP_3))
        .child(body(desc.prompt.clone(), color::FG).whitespace_normal())
        .child(meta(desc.detail).whitespace_normal());
    let mut shell = modal_card()
        .child(header)
        .child(div().flex_none().h(px(HAIRLINE)).bg(color::LINE))
        .child(copy);
    if let Some(status) = dialog_status(dialog) {
        shell = shell.child(status_row(STATUS_SELECTOR, STATUS_GLYPH_SELECTOR, &status));
    }
    shell.child(dialog_actions(desc, dialog.pending(), ui))
}

fn dialog_actions(desc: &DestructiveConfirmDesc, pending: bool, ui: &mut Ui) -> Div {
    let cancel = styled_button(
        CANCEL_SCOPE,
        desc.cancel_label,
        ButtonVariant::Ghost,
        row::ROW_SM,
        true,
        ui,
    )
    .on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
        view.close_destructive_confirm(cx);
    }));
    let confirm = danger_confirm_button(desc.confirm_label, !pending, ui);
    hrow(space::SP_2)
        .flex_none()
        .justify_end()
        .px(px(space::SP_3))
        .pb(px(space::SP_3))
        .child(cancel)
        .child(confirm)
}

fn danger_confirm_button(label: &'static str, enabled: bool, ui: &mut Ui) -> Stateful<Div> {
    let focus = ui.inputs.tab_stop_handle(CONFIRM_SCOPE, ui.cx);
    let base = hrow(space::SP_2)
        .id(element_id(CONFIRM_SCOPE))
        .debug_selector(|| CONFIRM_SCOPE.to_string())
        .role(Role::Button)
        .aria_label(label)
        .flex_none()
        .h(px(row::ROW_SM))
        .px(px(space::SP_3))
        .justify_center()
        .rounded(px(radius::R_3))
        .bg(tint::DANGER_BG)
        .border(px(HAIRLINE))
        .border_color(tint::DANGER_BORDER)
        .child(glyph(failed_glyph()))
        .child(body(label, state::ERROR));
    if enabled {
        base.track_focus(&focus)
            .focus(focus_ring)
            .cursor_pointer()
            .on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
                view.submit_destructive_confirm(cx);
            }))
    } else {
        base.opacity(opacity::DISABLED_OPACITY)
    }
}
