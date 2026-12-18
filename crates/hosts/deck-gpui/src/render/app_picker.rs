//! App picker dialog of `docs/specs/ui/08-app-picker.md`.
//!
//! Presentation plumbing only: entries are host-supplied, creation, pending
//! gating, and error codes belong to the model and host. All copy here is
//! interim — 08-app-picker.md marks the exact copy TBD.

use gpui::{
    ClickEvent, Div, InteractiveElement, KeyDownEvent, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::{AppPickerDialogFrame, AppPickerFrame, ChromeInput, ShellInput};

use crate::describe::add_worker::DialogStatus;
use crate::describe::app_picker::{
    CREATING_COPY, EMPTY_DETAIL, EMPTY_TITLE, ENTRY_DISABLED_REASON, EntryDesc, HINT, TITLE,
    dialog_status, entries,
};
use crate::render::Ui;
use crate::render::pane::empty_state;
use crate::render::style::{
    element_id, focus_ring, glyph, hrow, meta, overlay_scrim, overlay_shadow, typed,
};
use crate::tokens::{color, focus, layout, radius, row, space, state, typo};

const HAIRLINE: f32 = layout::HAIRLINE;
// TBD: components.md › Key / chord specifies 1×6px padding and a 2px bottom
// border; neither has a tokens.json width token.
/// Horizontal kbd chip padding in points.
const KBD_PAD_X: f32 = 6.0;
/// Bottom kbd chip border width in points.
const KBD_BOTTOM_BORDER: f32 = 2.0;

/// Device-local focus scope of the overlay container.
pub(crate) const OVERLAY_SCOPE: &str = "chrome/app-picker/overlay";
/// Focus scope and debug selector of the dialog close chip.
pub(crate) const CLOSE_SCOPE: &str = "chrome:app-picker-close";
/// Debug selector of the overlay.
pub(crate) const OVERLAY_SELECTOR: &str = "chrome:app-picker-overlay";
/// Debug selector of the AP-4 empty state.
pub(crate) const EMPTY_SELECTOR: &str = "chrome:app-picker-empty";
/// Prefix of every entry row scope and debug selector.
pub(crate) const ENTRY_PREFIX: &str = "chrome:app-picker-entry:";

/// Scope and debug selector of one entry row.
pub(crate) fn entry_scope(app: &str) -> String {
    format!("{ENTRY_PREFIX}{app}")
}

/// Centered occluding app-picker overlay, or nothing when closed.
pub(crate) fn overlay(frame: &AppPickerFrame, ui: &mut Ui) -> Option<Stateful<Div>> {
    let AppPickerFrame::Open(dialog) = frame else {
        return None;
    };
    let focus = ui.inputs.focus_handle(OVERLAY_SCOPE, ui.cx);
    Some(
        div()
            .id(element_id(OVERLAY_SCOPE))
            .debug_selector(|| OVERLAY_SELECTOR.to_string())
            .role(Role::Dialog)
            .aria_label(TITLE)
            .track_focus(&focus)
            .absolute()
            .inset_0()
            .bg(overlay_scrim())
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .on_key_down(ui.cx.listener(|view, event: &KeyDownEvent, window, cx| {
                view.key_down_app_picker_overlay(event, window, cx);
            }))
            .child(dialog_shell(dialog, ui)),
    )
}

/// Dialog frame: header, entries or AP-4 empty state, status, and hint.
fn dialog_shell(dialog: &AppPickerDialogFrame, ui: &mut Ui) -> Div {
    let header = hrow(space::SP_2)
        .flex_none()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .child(typed(TITLE, typo::HEADING, color::FG))
        .child(div().flex_1())
        .child(close_chip(ui));
    let entries = entries(dialog);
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
    shell = if entries.is_empty() {
        shell.child(
            div()
                .id(element_id(EMPTY_SELECTOR))
                .debug_selector(|| EMPTY_SELECTOR.to_string())
                .flex()
                .flex_none()
                .py(px(space::SP_3))
                .child(empty_state(EMPTY_TITLE, EMPTY_DETAIL)),
        )
    } else {
        shell.child(entries_list(&entries, dialog.pending(), ui))
    };
    if let Some(status) = dialog_status(dialog) {
        shell = shell.child(status_row(&status));
    }
    shell.child(
        div()
            .flex_none()
            .px(px(space::SP_3))
            .pb(px(space::SP_3))
            .child(meta(HINT)),
    )
}

/// Close chip styled as a kbd key (components.md › Key / chord).
fn close_chip(ui: &mut Ui) -> Stateful<Div> {
    let close = ShellInput::Chrome(ChromeInput::CloseAppPicker);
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

/// Host-supplied entries; disabled and dimmed while pending (AP-20).
fn entries_list(entries: &[EntryDesc], pending: bool, ui: &mut Ui) -> Div {
    let mut list = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(space::SP_1))
        .px(px(space::SP_3))
        .py(px(space::SP_2));
    for entry in entries {
        list = list.child(entry_row(entry, pending, ui));
    }
    list
}

/// One entry row: name plus id/mode meta; click or keyboard activates it.
fn entry_row(entry: &EntryDesc, pending: bool, ui: &mut Ui) -> Stateful<Div> {
    let selector = entry_scope(&entry.app);
    // GPUI 0.3 has no aria-disabled builder; disabled entries are non-focusable
    // and expose the state and reason through label and description.
    let (label, description) = if pending {
        (
            format!("{} · disabled", entry.name),
            ENTRY_DISABLED_REASON.to_owned(),
        )
    } else {
        (entry.name.clone(), entry.meta.clone())
    };
    let scope = entry_scope(&entry.app);
    let focus = ui.inputs.tab_stop_handle(&scope, ui.cx);
    let selected = !pending && focus.is_focused(ui.window);
    let base = div()
        .id(element_id(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(label)
        .aria_description(description)
        .relative()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(space::SP_1))
        .px(px(space::SP_3))
        .py(px(space::SP_2))
        .rounded(px(radius::R_3))
        .border(px(HAIRLINE))
        .border_color(if selected {
            color::LINE_STRONG
        } else {
            color::LINE
        })
        .bg(if selected { color::BG_3 } else { color::BG_2 })
        .when(selected, |row| row.child(entry_selected_mark()))
        .child(typed(entry.name.clone(), typo::MONO_UI, color::FG))
        .child(meta(entry.meta.clone()));
    if pending {
        return base
            .opacity(crate::tokens::opacity::DISABLED_OPACITY)
            .border_color(color::LINE_SUBTLE)
            .child(meta(format!("{} · {CREATING_COPY}", entry.name)));
    }
    let submit = ShellInput::Chrome(ChromeInput::SubmitAppPickerEntry {
        app: entry.app.clone(),
    });
    base.track_focus(&focus)
        .focus(focus_ring)
        .cursor_pointer()
        .hover(|style| style.bg(color::BG_3))
        .active(|style| style.bg(color::BG_4))
        .on_click(ui.cx.listener(move |view, _: &ClickEvent, _, cx| {
            // Creation gates in the model; the host starts the sequence.
            let _delivery = view.emit(submit.clone(), cx);
        }))
}

fn entry_selected_mark() -> Div {
    div()
        .absolute()
        .left_0()
        .top_0()
        .bottom_0()
        .w(px(focus::ROW_WIDTH))
        .bg(color::ACCENT)
}

/// Waiting or inline-failure status row.
fn status_row(status: &DialogStatus) -> Div {
    let selector = if status.failed {
        "chrome:app-picker-error"
    } else {
        "chrome:app-picker-pending"
    };
    let glyph_selector = if status.failed {
        "chrome:app-picker-error-glyph"
    } else {
        "chrome:app-picker-pending-glyph"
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
