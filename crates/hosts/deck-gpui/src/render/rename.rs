//! Device-local rename prompt of `docs/specs/ui/07-projects-actions.md`.

use gpui::{
    ClickEvent, Div, InteractiveElement, KeyDownEvent, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::{RenameDialogFrame, RenameFrame};

use crate::describe::add_worker::{paste_field_border, paste_field_hover_border};
use crate::describe::rename::{RenameDesc, describe_rename, dialog_status};
use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::dialog::{OverlaySpec, close_chip, modal_card, modal_overlay, status_row};
use crate::render::ime;
use crate::render::style::{element_id, hrow, label, meta, typed};
use crate::tokens::{color, layout, opacity, radius, row, space, typo};

const HAIRLINE: f32 = layout::HAIRLINE;

/// Device-local scope of the rename overlay container.
pub(crate) const OVERLAY_SCOPE: &str = "chrome/rename/overlay";
/// Device-local scope of the rename modal backdrop.
pub(crate) const BACKDROP_SCOPE: &str = "chrome/rename/backdrop";
/// Device-local scope of the single-line rename draft and focus handle.
pub(crate) const FIELD_SCOPE: &str = "chrome/rename/field";
/// Debug selector of the rename overlay.
pub(crate) const OVERLAY_SELECTOR: &str = "chrome:rename-overlay";
/// Debug selector of the rename backdrop.
pub(crate) const BACKDROP_SELECTOR: &str = "chrome:rename-backdrop";
/// Debug selector of the single-line rename field.
pub(crate) const FIELD_SELECTOR: &str = "chrome:rename-field";
/// Focus scope and debug selector of the rename submit button.
pub(crate) const SUBMIT_SCOPE: &str = "chrome:rename-submit";
/// Focus scope and debug selector of the rename cancel button.
pub(crate) const CANCEL_SCOPE: &str = "chrome:rename-cancel";
/// Focus scope and debug selector of the rename close chip.
pub(crate) const CLOSE_SCOPE: &str = "chrome:rename-close";
/// Debug selector of the inline waiting/error status row.
pub(crate) const STATUS_SELECTOR: &str = "chrome:rename-status";
/// Debug selector of the inline status glyph.
pub(crate) const STATUS_GLYPH_SELECTOR: &str = "chrome:rename-status-glyph";

/// Centered device-local rename prompt, or nothing when closed.
pub(crate) fn overlay(frame: &RenameFrame, ui: &mut Ui) -> Option<Stateful<Div>> {
    let RenameFrame::Dialog(dialog) = frame else {
        return None;
    };
    let desc = describe_rename(dialog);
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
            view.close_rename(cx);
        }),
        ui.cx.listener(|view, event: &KeyDownEvent, window, cx| {
            view.key_down_rename_overlay(event, window, cx);
        }),
        card,
        ui,
    ))
}

fn dialog_shell(dialog: &RenameDialogFrame, desc: &RenameDesc, ui: &mut Ui) -> Div {
    let pending = dialog.pending();
    let has_error = !pending && dialog.error().is_some();
    let close = close_chip(
        CLOSE_SCOPE,
        ui.cx.listener(|view, _: &ClickEvent, _, cx| {
            view.close_rename(cx);
        }),
        ui,
    );
    let header = hrow(space::SP_2)
        .flex_none()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .border_b(px(HAIRLINE))
        .border_color(color::LINE)
        .child(typed(desc.title, typo::HEADING, color::FG))
        .child(div().flex_1())
        .child(close);
    let mut shell = modal_card()
        .child(header)
        .child(field_section(desc, has_error, pending, ui));
    if let Some(status) = dialog_status(dialog) {
        shell = shell.child(status_row(STATUS_SELECTOR, STATUS_GLYPH_SELECTOR, &status));
    }
    shell.child(footer(desc, pending, ui))
}

fn field_section(desc: &RenameDesc, has_error: bool, pending: bool, ui: &mut Ui) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(space::SP_1))
        .px(px(space::SP_3))
        .py(px(space::SP_3))
        .child(label(desc.field_label))
        .child(field(desc, has_error, pending, ui))
}

fn field(desc: &RenameDesc, has_error: bool, pending: bool, ui: &mut Ui) -> Stateful<Div> {
    let draft = ui.inputs.draft(FIELD_SCOPE).unwrap_or_default();
    let handle = ui.inputs.tab_stop_handle(FIELD_SCOPE, ui.cx);
    let focused = handle.is_focused(ui.window);
    let border = paste_field_border(has_error, focused);
    let is_empty = draft.is_empty() && ui.composing(FIELD_SCOPE).is_none();
    let (text, hue) = if is_empty {
        (desc.placeholder.to_owned(), color::FG_DIM)
    } else {
        (draft, color::FG)
    };
    let takes_text = focused && !pending;
    let (head, tail) = ime::caret_slots(
        is_empty,
        takes_text,
        FIELD_SCOPE,
        &handle,
        typo::MONO_UI,
        ui,
        caret,
    );
    div()
        .id(element_id(FIELD_SELECTOR))
        .debug_selector(|| FIELD_SELECTOR.to_string())
        .role(Role::TextInput)
        .aria_label(desc.field_label)
        .aria_placeholder(desc.placeholder)
        .track_focus(&handle)
        .flex()
        .flex_row()
        .items_center()
        .flex_none()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(border)
        .bg(color::BG_1)
        .when(pending, |field| field.opacity(opacity::DISABLED_OPACITY))
        .when(!pending, |field| field.cursor_text())
        .when(!has_error && !focused && !pending, |field| {
            field.hover(|style| style.border_color(paste_field_hover_border()))
        })
        .on_key_down(ui.cx.listener(|view, event: &KeyDownEvent, _, cx| {
            view.key_down_rename_field(event, cx);
        }))
        .children(head)
        .child(typed(text, typo::MONO_UI, hue).min_w(px(0.0)).truncate())
        .children(tail)
}

fn caret() -> Div {
    div()
        .flex_none()
        .w(px(HAIRLINE))
        .h(px(typo::MONO_UI.line))
        .bg(color::ACCENT)
}

fn footer(desc: &RenameDesc, pending: bool, ui: &mut Ui) -> Div {
    let cancel = styled_button(
        CANCEL_SCOPE,
        desc.cancel_label,
        ButtonVariant::Ghost,
        row::ROW_SM,
        true,
        ui,
    )
    .on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
        view.close_rename(cx);
    }));
    let enabled = !pending;
    let submit = styled_button(
        SUBMIT_SCOPE,
        desc.submit_label,
        ButtonVariant::Primary,
        row::ROW_SM,
        enabled,
        ui,
    );
    let submit = if enabled {
        submit.on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
            view.submit_rename(cx);
        }))
    } else {
        submit
    };
    hrow(space::SP_2)
        .flex_none()
        .px(px(space::SP_3))
        .pb(px(space::SP_3))
        .child(meta(desc.hint))
        .child(div().flex_1())
        .child(cancel)
        .child(submit)
}
