//! The add-worker dialog and success notice of
//! `docs/specs/ui/09-add-worker.md`, laid out as the approved design page.
//!
//! Presentation plumbing only: validation, the pin, and the connection belong
//! to the deck host; the command copy and the countdown are view-local.

use gpui::{
    ClickEvent, Div, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::{
    AddWorkerDialogFrame, AddWorkerFrame, AddWorkerPhase, ChromeInput, LinkMark, ShellInput,
};

use crate::describe::add_worker::{
    HINT, PAIR_COMMAND, PAIRED_PREFIX, STEP_PASTE, STEP_RUN, connecting_copy, failed_advice,
    failed_copy, paste_field_border, paste_field_hover_border,
};
use crate::describe::glyph::{Glyph, failed_glyph, link_glyph, waiting_glyph};
use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::dialog::{close_chip, modal_card};
use crate::render::ime;
use crate::render::style::{
    body, body_weight, element_id, glyph, hrow, meta, overlay_scrim, overlay_shadow, typed,
};
use crate::tokens::{color, layout, opacity, radius, row, space, typo};

const HAIRLINE: f32 = layout::HAIRLINE;

/// Device-local scope of the paste field's draft and focus handle.
pub(crate) const PASTE_SCOPE: &str = "chrome/add-worker/payload";
/// Device-local focus scope of the overlay container.
pub(crate) const OVERLAY_SCOPE: &str = "chrome/add-worker/overlay";
/// Focus scope and debug selector of the dialog close chip.
pub(crate) const CLOSE_SCOPE: &str = "chrome:add-worker-close";
/// Focus scope and debug selector of the `Connect` button.
pub(crate) const SUBMIT_SCOPE: &str = "chrome:add-worker-submit";
/// Focus scope and debug selector of the command copy button.
pub(crate) const COPY_SCOPE: &str = "chrome:add-worker-copy";

/// Paste field height (design: three small rows).
const PASTE_FIELD_HEIGHT: f32 = row::ROW_SM * 3.0;

/// Weight of the worker name, the design's bold object name.
const NAME_WEIGHT: u16 = typo::HEADING.weight;

/// Centered add-worker overlay of `frame`, or nothing when it is closed.
///
/// Uses the backdrop scrim so background text never bleeds through, and
/// occludes mouse input behind the modal.
pub(crate) fn overlay(frame: &AddWorkerFrame, ui: &mut Ui) -> Option<Stateful<Div>> {
    let AddWorkerFrame::Dialog(dialog) = frame else {
        return None;
    };
    let card = card(dialog, ui);
    let focus = ui.inputs.focus_handle(OVERLAY_SCOPE, ui.cx);
    Some(
        div()
            .id(element_id(OVERLAY_SCOPE))
            .debug_selector(|| "chrome:add-worker-overlay".to_string())
            .role(Role::Dialog)
            .aria_label("Add worker")
            .track_focus(&focus)
            .absolute()
            .inset_0()
            .bg(overlay_scrim())
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .on_key_down(ui.cx.listener(|view, event: &KeyDownEvent, window, cx| {
                view.key_down_add_worker_overlay(event, window, cx);
            }))
            .child(card),
    )
}

fn card(dialog: &AddWorkerDialogFrame, ui: &mut Ui) -> Div {
    let close = ShellInput::Chrome(ChromeInput::CloseAddWorker);
    let on_close = ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
        let _delivery = view.emit(close.clone(), cx);
    });
    let header = hrow(space::SP_2)
        .justify_between()
        .child(typed("Add worker", typo::HEADING, color::FG))
        .child(close_chip(CLOSE_SCOPE, on_close, ui));
    let has_error = matches!(dialog.phase(), AddWorkerPhase::Failed { .. });
    let mut card = modal_card()
        .p(px(space::SP_4))
        .gap(px(space::SP_3))
        .child(header)
        .child(body(STEP_RUN, color::FG_MUTED).whitespace_normal())
        .child(command_row(ui))
        .child(body(STEP_PASTE, color::FG_MUTED))
        .child(paste_field(has_error, dialog.connecting(), ui));
    if let AddWorkerPhase::Failed { code } = dialog.phase() {
        card = card.child(failure(code));
        if let Some(advice) = failed_advice(code) {
            card = card.child(body(advice, color::FG_MUTED).whitespace_normal());
        }
    }
    card.child(action_row(dialog, ui))
}

/// Step 1: the read-only command and its copy action.
fn command_row(ui: &mut Ui) -> Div {
    let copy = styled_button(
        COPY_SCOPE,
        "Copy",
        ButtonVariant::Secondary,
        row::ROW_MD,
        true,
        ui,
    )
    .on_click(
        ui.cx
            .listener(|view, _: &ClickEvent, _, cx| view.copy_pair_command(cx)),
    );
    let command = hrow(space::SP_2)
        .id(element_id("chrome:add-worker-command"))
        .debug_selector(|| "chrome:add-worker-command".to_string())
        .role(Role::Label)
        .aria_label("Command for the worker")
        .flex_1()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .bg(color::BG_1)
        .child(typed(PAIR_COMMAND, typo::MONO_UI, color::FG));
    let copied = ui.inputs.add_worker.copied();
    hrow(space::SP_2)
        .child(command)
        .child(copy)
        .when(copied, |row| {
            row.child(meta("Copied").debug_selector(|| "chrome:add-worker-copied".to_string()))
        })
}

/// Step 2: the multi-line paste field, device-local draft in mono.
fn paste_field(has_error: bool, disabled: bool, ui: &mut Ui) -> Stateful<Div> {
    let draft = ui.inputs.draft(PASTE_SCOPE).unwrap_or_default();
    let handle = ui.inputs.tab_stop_handle(PASTE_SCOPE, ui.cx);
    let focused = handle.is_focused(ui.window) && !disabled;
    let border = paste_field_border(has_error, focused);
    let is_empty = draft.is_empty() && ui.composing(PASTE_SCOPE).is_none();
    let (head, tail) = ime::caret_slots(
        is_empty,
        focused,
        PASTE_SCOPE,
        &handle,
        typo::MONO_UI,
        ui,
        caret,
    );
    let content = paste_field_content(draft, is_empty, head, tail);
    let selector = if disabled {
        "chrome:add-worker-field-disabled"
    } else {
        "chrome:add-worker-field"
    };
    div()
        .id(element_id(PASTE_SCOPE))
        .debug_selector(move || selector.to_string())
        .role(Role::TextInput)
        .aria_label("Pair info")
        .track_focus(&handle)
        .flex_none()
        .w_full()
        .min_w(px(0.0))
        .h(px(PASTE_FIELD_HEIGHT))
        .overflow_y_scroll()
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(border)
        .bg(color::BG_1)
        .when(disabled, |field| field.opacity(opacity::DISABLED_OPACITY))
        .when(!disabled, |field| field.cursor_text())
        .when(!disabled && !has_error && !focused, |field| {
            field.hover(|style| style.border_color(paste_field_hover_border()))
        })
        .on_key_down(ui.cx.listener(move |view, event: &KeyDownEvent, _, cx| {
            view.key_down_add_worker(PASTE_SCOPE, event, cx);
        }))
        .child(content)
}

fn paste_field_content(draft: String, is_empty: bool, head: Option<Div>, tail: Option<Div>) -> Div {
    let text = if is_empty {
        typed("paste pair info", typo::MONO_UI, color::FG_DIM)
    } else {
        typed(draft, typo::MONO_UI, color::FG)
    };
    let row = div()
        .flex()
        .flex_row()
        .flex_none()
        .w_full()
        .min_w(px(0.0))
        .px(px(space::SP_3))
        .py(px(space::SP_2));
    if is_empty {
        row.items_center()
            .children(head)
            .child(text.flex_1().min_w(px(0.0)).whitespace_normal())
    } else {
        row.items_end()
            .child(text.flex_1().min_w(px(0.0)).whitespace_normal())
            .children(tail)
    }
}

/// Text cursor in `accent`, drawn after the draft text.
fn caret() -> Div {
    div()
        .flex_none()
        .w(px(HAIRLINE))
        .h(px(typo::MONO_UI.line))
        .bg(color::ACCENT)
}

/// A state glyph with its debug selector.
fn marked(selector: &'static str, mark: Glyph) -> Stateful<Div> {
    div()
        .id(element_id(selector))
        .debug_selector(move || selector.to_string())
        .flex_none()
        .child(glyph(mark))
}

/// Error square and `failed · <code>`.
fn failure(code: &'static str) -> Stateful<Div> {
    let copy = failed_copy(code);
    hrow(space::SP_2)
        .id(element_id("chrome:add-worker-error"))
        .debug_selector(|| "chrome:add-worker-error".to_string())
        .role(Role::Alert)
        .aria_label(copy.clone())
        .child(marked("chrome:add-worker-error-glyph", failed_glyph()))
        .child(meta(copy))
}

/// The status or chord hint at the left and `Connect` at the right.
fn action_row(dialog: &AddWorkerDialogFrame, ui: &mut Ui) -> Div {
    let status = match dialog.phase() {
        AddWorkerPhase::Connecting {
            worker_title,
            deadline,
        } => {
            let now = ui.cx.background_executor().now();
            let left = deadline.map(|until| until.saturating_duration_since(now));
            connecting_status(worker_title, connecting_copy(left)).into_any_element()
        }
        AddWorkerPhase::Idle | AddWorkerPhase::Failed { .. } => meta(HINT).into_any_element(),
    };
    let enabled = !dialog.connecting() && ui.inputs.has_pair_info();
    let button = styled_button(
        SUBMIT_SCOPE,
        "Connect",
        ButtonVariant::Primary,
        row::ROW_MD,
        enabled,
        ui,
    );
    let button = if enabled {
        button.on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
            view.submit_add_worker(PASTE_SCOPE, cx);
        }))
    } else {
        button
    };
    hrow(space::SP_2)
        .justify_between()
        .child(status)
        .child(button)
}

fn connecting_status(worker_title: &str, copy: String) -> Stateful<Div> {
    let selector = format!("chrome:add-worker-pending:{copy}");
    hrow(space::SP_2)
        .id(element_id("chrome:add-worker-pending"))
        .debug_selector(|| "chrome:add-worker-pending".to_string())
        .role(Role::Status)
        .aria_label(format!("{worker_title} · {copy}"))
        .min_w(px(0.0))
        .child(marked("chrome:add-worker-pending-glyph", waiting_glyph()))
        .child(body_weight(worker_title.to_owned(), color::FG, NAME_WEIGHT))
        .child(meta(copy).debug_selector(move || selector))
}

/// The `paired · <name>` notice above the status bar (AW-13), if shown.
pub(crate) fn paired_notice(ui: &mut Ui) -> Option<Stateful<Div>> {
    let name = ui.inputs.add_worker.paired()?.to_owned();
    let label = format!("{PAIRED_PREFIX}{name}");
    Some(
        hrow(space::SP_2)
            .id(element_id("chrome:paired-notice"))
            .debug_selector(|| "chrome:paired-notice".to_string())
            .role(Role::Status)
            .aria_label(label)
            .absolute()
            .right(px(space::SP_4))
            .bottom(px(layout::STATUS_HEIGHT + space::SP_4))
            .px(px(space::SP_3))
            .py(px(space::SP_2))
            .bg(color::BG_2)
            .border(px(HAIRLINE))
            .border_color(color::LINE_STRONG)
            .rounded(px(radius::R_6))
            .shadow(overlay_shadow())
            .child(glyph(link_glyph(LinkMark::FilledDot)))
            .child(
                hrow(space::SP_1)
                    .child(body(PAIRED_PREFIX.trim_end(), color::FG))
                    .child(body_weight(name, color::FG, NAME_WEIGHT)),
            ),
    )
}
