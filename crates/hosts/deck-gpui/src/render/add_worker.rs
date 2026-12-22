//! Add-worker paste dialog and result surface of `docs/specs/ui/09-add-worker.md`.
//!
//! Presentation plumbing only: validation, the pin write, live application,
//! and the clipboard belong to the deck host. All copy here is interim —
//! 09-add-worker.md marks the exact dialog and result copy TBD.

use gpui::{
    ClickEvent, Div, InteractiveElement, KeyDownEvent, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::{
    AddWorkerDialogFrame, AddWorkerFrame, ChromeInput, ShellInput, WorkerRailEntry,
};

use crate::describe::add_worker::{
    DialogStatus, PAIRING_COPY, ResultDesc, ResultStatus, describe_result, dialog_status,
    paste_field_border, paste_field_hover_border,
};
use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::ime;
use crate::render::style::{
    body, element_id, focus_ring, glyph, hrow, label, meta, overlay_scrim, overlay_shadow, typed,
};
use crate::tokens::{color, layout, radius, row, space, state, typo};

const HAIRLINE: f32 = layout::HAIRLINE;

/// Device-local scope of the paste field's draft and focus handle.
pub(crate) const PASTE_SCOPE: &str = "chrome/add-worker/payload";
/// Device-local focus scope of the overlay container.
pub(crate) const OVERLAY_SCOPE: &str = "chrome/add-worker/overlay";
/// Focus scope and debug selector of the dialog close chip.
pub(crate) const CLOSE_SCOPE: &str = "chrome:add-worker-close";
/// Focus scope and debug selector of the dialog submit button.
pub(crate) const SUBMIT_SCOPE: &str = "chrome:add-worker-submit";
/// Focus scope and debug selector of the result copy action.
pub(crate) const COPY_SCOPE: &str = "chrome:add-worker-copy";
/// Focus scope and debug selector of the result dismiss action.
pub(crate) const DONE_SCOPE: &str = "chrome:add-worker-done";

/// Paste field height: three standard rows give multi-line payloads room.
const PASTE_FIELD_HEIGHT: f32 = row::ROW_MD * 3.0;

/// Deck payload box maximum height before it scrolls.
const PAYLOAD_MAX_HEIGHT: f32 = row::ROW_MD * 3.0;

// TBD: components.md › Key / chord specifies 1×6px padding and a 2px bottom
// border; neither has a tokens.json width token.
/// Horizontal kbd chip padding in points.
const KBD_PAD_X: f32 = 6.0;

/// Bottom kbd chip border width in points.
const KBD_BOTTOM_BORDER: f32 = 2.0;

/// Centered add-worker overlay of `frame`, or nothing when it is closed.
///
/// Uses the backdrop scrim and `shadow.overlay` so background text never
/// bleeds through, and occludes mouse input behind the modal.
pub(crate) fn overlay(
    frame: &AddWorkerFrame,
    workers: &[WorkerRailEntry],
    ui: &mut Ui,
) -> Option<Stateful<Div>> {
    let dialog = match frame {
        AddWorkerFrame::Closed => return None,
        AddWorkerFrame::Dialog(dialog) => paste_dialog(dialog, ui),
        AddWorkerFrame::Result(result) => result_dialog(&describe_result(result, workers), ui),
    };
    let focus = ui.inputs.focus_handle(OVERLAY_SCOPE, ui.cx);
    Some(
        div()
            .id(element_id(OVERLAY_SCOPE))
            .debug_selector(|| "chrome:add-worker-overlay".to_string())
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
            .child(dialog),
    )
}

/// Shared dialog chrome: heading, Esc close chip, and the hairline under it.
fn dialog_shell(children: Vec<Div>, ui: &mut Ui) -> Div {
    let header = hrow(space::SP_2)
        .flex_none()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        // TBD: exact dialog title copy (09-add-worker.md).
        .child(typed("Add worker", typo::HEADING, color::FG))
        .child(div().flex_1())
        .child(close_chip(ui));
    let mut shell = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(layout::DIALOG_WIDTH))
        .bg(color::BG_1)
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .rounded(px(radius::R_6))
        .shadow(overlay_shadow())
        .child(header);
    for child in children {
        shell = shell.child(child);
    }
    shell
}

/// Close chip styled as a kbd key (components.md › Key / chord).
fn close_chip(ui: &mut Ui) -> Stateful<Div> {
    let close = ShellInput::Chrome(ChromeInput::CloseAddWorker);
    let focus = ui.inputs.tab_stop_handle(CLOSE_SCOPE, ui.cx);
    div()
        .id(element_id(CLOSE_SCOPE))
        .debug_selector(|| CLOSE_SCOPE.to_string())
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
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            let _delivery = view.emit(close.clone(), cx);
        }))
        .child(typed("Esc", typo::MONO_META, color::FG_MUTED))
}

/// Paste dialog (AW-3, AW-5): lead copy, the payload field, Add, status, hint.
fn paste_dialog(dialog: &AddWorkerDialogFrame, ui: &mut Ui) -> Div {
    let pending = dialog.pending();
    let has_error = !pending && dialog.error().is_some();
    let mut children = vec![
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(space::SP_1))
            .flex_none()
            .px(px(space::SP_3))
            .py(px(space::SP_2))
            // TBD: exact lead copy (09-add-worker.md); interim copy follows
            // the pairing mockups.
            .child(body("Paste the connect info from", color::FG_MUTED))
            .child(typed("lattice pair", typo::MONO_UI, color::FG))
            .child(body("on the worker:", color::FG_MUTED)),
        input_row(has_error, pending, ui),
    ];
    if let Some(status) = dialog_status(dialog) {
        children.push(status_row(&status));
    }
    children.push(
        div()
            .flex_none()
            .px(px(space::SP_3))
            .pb(px(space::SP_3))
            // TBD: chord hint copy; Escape/enter chords are interim (AW open
            // question on a chrome chord).
            .child(meta("Enter adds · Esc closes")),
    );
    dialog_shell(children, ui)
}

/// Paste field and Add button row.
fn input_row(has_error: bool, pending: bool, ui: &mut Ui) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(space::SP_2))
        .flex_none()
        .px(px(space::SP_3))
        .pb(px(space::SP_2))
        .child(paste_field(has_error, ui))
        .child(submit_button(pending, ui))
        .when(pending, |row| {
            row.child(meta(format!("Add · {PAIRING_COPY}")))
        })
}

/// Add button: primary, disabled while a submission is in flight.
fn submit_button(pending: bool, ui: &mut Ui) -> Stateful<Div> {
    let enabled = !pending;
    let button = styled_button(
        SUBMIT_SCOPE,
        "Add",
        ButtonVariant::Primary,
        row::ROW_MD,
        enabled,
        ui,
    );
    if enabled {
        button.on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
            view.submit_add_worker(PASTE_SCOPE, cx);
        }))
    } else {
        button
    }
}

/// The payload paste field: device-local draft, mono text, accent caret.
fn paste_field(has_error: bool, ui: &mut Ui) -> Stateful<Div> {
    let draft = ui.inputs.draft(PASTE_SCOPE).unwrap_or_default();
    let handle = ui.inputs.tab_stop_handle(PASTE_SCOPE, ui.cx);
    let focused = handle.is_focused(ui.window);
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
    div()
        .id(element_id(PASTE_SCOPE))
        .debug_selector(|| "chrome:add-worker-field".to_string())
        .role(Role::TextInput)
        .aria_label("Connect payload")
        .track_focus(&handle)
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(PASTE_FIELD_HEIGHT))
        .max_h(px(PASTE_FIELD_HEIGHT * 2.0))
        .overflow_y_scroll()
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(border)
        .bg(color::BG_1)
        .cursor_text()
        .when(!has_error && !focused, |field| {
            field.hover(|style| style.border_color(paste_field_hover_border()))
        })
        .on_key_down(ui.cx.listener(move |view, event: &KeyDownEvent, _, cx| {
            view.key_down_add_worker(PASTE_SCOPE, event, cx);
        }))
        .child(content)
}

fn paste_field_content(draft: String, is_empty: bool, head: Option<Div>, tail: Option<Div>) -> Div {
    let text = if is_empty {
        // TBD: exact placeholder copy (09-add-worker.md).
        typed("paste payload", typo::MONO_UI, color::FG_DIM)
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

/// Dialog status row: waiting bar or inline-failure error square.
fn status_row(status: &DialogStatus) -> Div {
    let selector = if status.failed {
        "chrome:add-worker-error"
    } else {
        "chrome:add-worker-pending"
    };
    let glyph_selector = if status.failed {
        "chrome:add-worker-error-glyph"
    } else {
        "chrome:add-worker-pending-glyph"
    };
    let text = if status.failed {
        typed(status.copy.clone(), typo::MONO_META, state::ERROR)
    } else {
        meta(status.copy.clone())
    };
    hrow(space::SP_2)
        .flex_none()
        .px(px(space::SP_3))
        .pb(px(space::SP_2))
        .debug_selector(move || selector.to_string())
        .child(
            div()
                .id(element_id(glyph_selector))
                .debug_selector(move || glyph_selector.to_string())
                .flex_none()
                .child(glyph(status.glyph)),
        )
        .child(text)
}

/// Result surface (AW-7, AW-10, AW-12): live status, deck payload, footer.
fn result_dialog(desc: &ResultDesc, ui: &mut Ui) -> Div {
    let children = vec![
        result_status_row(&desc.status),
        div()
            .flex_none()
            .px(px(space::SP_3))
            .pb(px(space::SP_2))
            // TBD: exact detail copy (09-add-worker.md, AW-9/AW-13).
            .child(
                body(
                    "Pin this deck on the worker through its CLI; the worker may need a restart.",
                    color::FG_MUTED,
                )
                .whitespace_normal(),
            ),
        div()
            .flex_none()
            .px(px(space::SP_3))
            .pb(px(space::SP_1))
            .child(label("Deck payload")),
        payload_section(&desc.payload),
        result_footer(ui),
    ];
    dialog_shell(children, ui)
}

/// Live result status: FB-6 glyph plus paired title and FB status copy.
fn result_status_row(status: &ResultStatus) -> Div {
    let selector = format!("chrome:add-worker-result:{}", status.label);
    hrow(space::SP_2)
        .flex_none()
        .px(px(space::SP_3))
        .py(px(space::SP_2))
        .debug_selector(move || selector)
        .child(glyph(status.glyph))
        .child(meta(status.copy.clone()))
}

/// Deck payload box: wraps anywhere inside a bounded scroll container.
fn payload_section(deck_payload: &str) -> Div {
    // TBD: exact payload card styling and height are not spec'd; the Invite
    // command rules of components.md set mono 12px, `bg/0` + `line`, `r/4`,
    // and wrapping anywhere.
    div()
        .flex_none()
        .mx(px(space::SP_3))
        .mb(px(space::SP_2))
        .child(
            div()
                .id(element_id("chrome:add-worker-payload"))
                .debug_selector(|| "chrome:add-worker-payload".to_string())
                .w_full()
                .min_w(px(0.0))
                .p(px(space::SP_2))
                .max_h(px(PAYLOAD_MAX_HEIGHT))
                .overflow_y_scroll()
                .rounded(px(radius::R_3))
                .border(px(HAIRLINE))
                .border_color(color::LINE)
                .bg(color::BG_0)
                .child(
                    typed(deck_payload.to_owned(), typo::MONO_UI, color::FG)
                        .min_w(px(0.0))
                        .whitespace_normal(),
                ),
        )
}

/// Copy action (AW-14) and the dismiss button of the result surface.
fn result_footer(ui: &mut Ui) -> Div {
    let copy = ShellInput::Chrome(ChromeInput::CopyAddWorkerDeckPayload);
    let done = ShellInput::Chrome(ChromeInput::CloseAddWorker);
    let copy_button = styled_button(
        COPY_SCOPE,
        "Copy",
        ButtonVariant::Primary,
        row::ROW_SM,
        true,
        ui,
    )
    .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
        let _delivery = view.emit(copy.clone(), cx);
    }));
    let done_button = styled_button(
        DONE_SCOPE,
        "Done",
        ButtonVariant::Ghost,
        row::ROW_SM,
        true,
        ui,
    )
    .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
        let _delivery = view.emit(done.clone(), cx);
    }));
    // TBD: patterns.md › Inline action result defines Copying… / Copied /
    // failed feedback, but the deck model carries no clipboard outcome report.
    // The host owns the clipboard; inline copy feedback waits for that report.
    hrow(space::SP_2)
        .flex_none()
        .px(px(space::SP_3))
        .pb(px(space::SP_3))
        .child(copy_button)
        .child(div().flex_1())
        .child(done_button)
}
