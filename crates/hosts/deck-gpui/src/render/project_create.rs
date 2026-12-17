//! Create-project dialog of `docs/specs/ui/07-projects.md`.
//!
//! Presentation plumbing only: validation, the project create action, and
//! confirmed rows belong to the host and `/projects`. All copy here is
//! interim — 07-projects.md marks the exact dialog copy TBD.

use gpui::{
    ClickEvent, Div, InteractiveElement, KeyDownEvent, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};
use lattice_deck_model::{
    ChromeInput, ProjectCreateDialogFrame, ProjectCreateFields, ProjectCreateFrame, ShellInput,
};

use crate::describe::add_worker::{DialogStatus, paste_field_border, paste_field_hover_border};
use crate::describe::project_create::{
    BOUNDS_REASON, CREATING_COPY, FOLDER_LABEL, FOLDER_PLACEHOLDER, HINT, NAME_LABEL,
    NAME_PLACEHOLDER, SUBMIT_LABEL, TITLE, bounds_status, dialog_status, lead_copy,
};
use crate::render::Ui;
use crate::render::button::{ButtonVariant, styled_button};
use crate::render::style::{
    HAIRLINE, body, element_id, focus_ring, glyph, hrow, label, meta, overlay_scrim,
    overlay_shadow, typed,
};
use crate::tokens::{color, radius, row, space, state, typo};

// TBD: the dialog width comes from patterns.md (480pt) but is no token; it
// stays local here like the add-worker dialog and panel widths.
/// Create-project dialog width in points.
const DIALOG_WIDTH: f32 = 480.0;

// TBD: components.md › Key / chord specifies 1×6px padding and a 2px bottom
// border; neither has a tokens.json width token.
/// Horizontal kbd chip padding in points.
const KBD_PAD_X: f32 = 6.0;
/// Bottom kbd chip border width in points.
const KBD_BOTTOM_BORDER: f32 = 2.0;

/// Device-local scope of the name field's draft and focus handle.
pub(crate) const NAME_SCOPE: &str = "chrome/project-create/name";
/// Device-local scope of the folder field's draft and focus handle.
pub(crate) const FOLDER_SCOPE: &str = "chrome/project-create/folder";
/// Device-local focus scope of the overlay container.
pub(crate) const OVERLAY_SCOPE: &str = "chrome/project-create/overlay";
/// Focus scope and debug selector of the dialog close chip.
pub(crate) const CLOSE_SCOPE: &str = "chrome:project-create-close";
/// Focus scope and debug selector of the dialog submit button.
pub(crate) const SUBMIT_SCOPE: &str = "chrome:project-create-submit";
/// Debug selector of the overlay.
pub(crate) const OVERLAY_SELECTOR: &str = "chrome:project-create-overlay";
/// Debug selector of the name field.
pub(crate) const NAME_SELECTOR: &str = "chrome:project-create-name";
/// Debug selector of the folder field.
pub(crate) const FOLDER_SELECTOR: &str = "chrome:project-create-folder";
/// Debug selector of the interim over-bound disabled reason.
pub(crate) const BOUNDS_REASON_SELECTOR: &str = "chrome:project-create-bounds-reason";

/// Centered create-project overlay, or nothing when closed.
///
/// Uses the backdrop scrim and `shadow.overlay` so background text never
/// bleeds through, and occludes mouse input behind the modal.
pub(crate) fn overlay(frame: &ProjectCreateFrame, ui: &mut Ui) -> Option<Stateful<Div>> {
    let ProjectCreateFrame::Dialog(dialog) = frame else {
        return None;
    };
    let focus = ui.inputs.focus_handle(OVERLAY_SCOPE, ui.cx);
    Some(
        div()
            .id(element_id(OVERLAY_SCOPE))
            .debug_selector(|| OVERLAY_SELECTOR.to_string())
            .track_focus(&focus)
            .absolute()
            .inset_0()
            .bg(overlay_scrim())
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .on_key_down(ui.cx.listener(|view, event: &KeyDownEvent, window, cx| {
                view.key_down_project_create_overlay(event, window, cx);
            }))
            .child(dialog_shell(dialog, ui)),
    )
}

/// Dialog frame: header with title and Esc close chip, lead, fields, footer.
fn dialog_shell(dialog: &ProjectCreateDialogFrame, ui: &mut Ui) -> Div {
    let pending = dialog.pending();
    let in_bounds = drafts_in_bounds(ui);
    let out_of_bounds = !pending && !in_bounds;
    let has_error = !pending && (dialog.error().is_some() || !in_bounds);
    let header = hrow(space::SP_2)
        .flex_none()
        .h(px(row::ROW_MD))
        .px(px(space::SP_3))
        .border_b(px(HAIRLINE))
        .border_color(color::LINE)
        .child(typed(TITLE, typo::HEADING, color::FG))
        .child(div().flex_1())
        .child(close_chip(ui));
    let mut shell = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(DIALOG_WIDTH))
        .bg(color::BG_1)
        .border(px(HAIRLINE))
        .border_color(color::LINE_STRONG)
        .rounded(px(radius::R_6))
        .shadow(overlay_shadow())
        .child(header)
        .child(
            div()
                .flex_none()
                .px(px(space::SP_3))
                .py(px(space::SP_2))
                .child(body(lead_copy(dialog.worker_title()), color::FG_MUTED).whitespace_normal()),
        )
        .child(fields(has_error, ui));
    let status = if out_of_bounds {
        Some(bounds_status())
    } else {
        dialog_status(dialog)
    };
    if let Some(status) = status {
        shell = shell.child(status_row(&status));
    }
    shell.child(footer(pending, out_of_bounds, ui))
}

/// Whether both device-local drafts fit the project-create field bounds.
fn drafts_in_bounds(ui: &Ui) -> bool {
    let name = ui.inputs.draft(NAME_SCOPE).unwrap_or_default();
    let folder = ui.inputs.draft(FOLDER_SCOPE).unwrap_or_default();
    ProjectCreateFields::try_new(name, folder).is_ok()
}

/// Close chip styled as a kbd key (components.md › Key / chord).
fn close_chip(ui: &mut Ui) -> Stateful<Div> {
    let close = ShellInput::Chrome(ChromeInput::CloseProjectCreate);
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

/// Exactly the two fields of PS-8: name and folder-on-worker.
fn fields(has_error: bool, ui: &mut Ui) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(space::SP_2))
        .px(px(space::SP_3))
        .pb(px(space::SP_2))
        .child(field_column(
            NAME_LABEL,
            field(
                FieldSpec {
                    scope: NAME_SCOPE,
                    selector: NAME_SELECTOR,
                    label: NAME_LABEL,
                    placeholder: NAME_PLACEHOLDER,
                    mono: false,
                    has_error,
                },
                ui,
            ),
        ))
        .child(field_column(
            FOLDER_LABEL,
            field(
                FieldSpec {
                    scope: FOLDER_SCOPE,
                    selector: FOLDER_SELECTOR,
                    label: FOLDER_LABEL,
                    placeholder: FOLDER_PLACEHOLDER,
                    mono: true,
                    has_error,
                },
                ui,
            ),
        ))
}

fn field_column(text: &'static str, input: Stateful<Div>) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(space::SP_1))
        .child(label(text))
        .child(input)
}

/// Static styling and accessibility metadata of one dialog field.
struct FieldSpec {
    scope: &'static str,
    selector: &'static str,
    label: &'static str,
    placeholder: &'static str,
    mono: bool,
    has_error: bool,
}

/// One dialog input styled per components.md › Input.
fn field(spec: FieldSpec, ui: &mut Ui) -> Stateful<Div> {
    let FieldSpec {
        scope,
        selector,
        label,
        placeholder,
        mono,
        has_error,
    } = spec;
    let draft = ui.inputs.draft(scope).unwrap_or_default();
    let handle = ui.inputs.tab_stop_handle(scope, ui.cx);
    let focused = handle.is_focused(ui.window);
    let border = paste_field_border(has_error, focused);
    let is_empty = draft.is_empty();
    let (text, hue) = if is_empty {
        (placeholder.to_owned(), color::FG_DIM)
    } else {
        (draft, color::FG)
    };
    let text = if mono {
        typed(text, typo::MONO_UI, hue)
    } else {
        typed(text, typo::BODY, hue)
    };
    div()
        .id(element_id(selector))
        .debug_selector(|| selector.to_string())
        .role(Role::TextInput)
        .aria_label(label)
        .aria_placeholder(placeholder)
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
        .cursor_text()
        .when(!has_error && !focused, |field| {
            field.hover(|style| style.border_color(paste_field_hover_border()))
        })
        .on_key_down(ui.cx.listener(move |view, event: &KeyDownEvent, _, cx| {
            view.key_down_project_create_field(scope, event, cx);
        }))
        .when(focused && is_empty, |field| field.child(caret()))
        .child(text.min_w(px(0.0)).truncate())
        .when(focused && !is_empty, |field| field.child(caret()))
}

/// Text cursor in `accent`, drawn after the draft text.
fn caret() -> Div {
    div()
        .flex_none()
        .w(px(HAIRLINE))
        .h(px(typo::MONO_UI.line))
        .bg(color::ACCENT)
}

/// Waiting or inline-failure status row.
fn status_row(status: &DialogStatus) -> Div {
    let selector = if status.failed {
        "chrome:project-create-error"
    } else {
        "chrome:project-create-pending"
    };
    let glyph_selector = if status.failed {
        "chrome:project-create-error-glyph"
    } else {
        "chrome:project-create-pending-glyph"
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

/// Footer with the hint, optional disabled reason, and primary Create action.
fn footer(pending: bool, out_of_bounds: bool, ui: &mut Ui) -> Div {
    let mut footer = hrow(space::SP_2)
        .flex_none()
        .px(px(space::SP_3))
        .pb(px(space::SP_3))
        .child(meta(HINT))
        .child(div().flex_1());
    if out_of_bounds {
        footer = footer.child(disabled_reason());
    } else if pending {
        footer = footer.child(meta(format!("{SUBMIT_LABEL} · {CREATING_COPY}")));
    }
    footer.child(submit_button(pending || out_of_bounds, ui))
}

/// Interim inline disabled reason for an over-bound draft (patterns.md).
fn disabled_reason() -> Stateful<Div> {
    div()
        .id(element_id(BOUNDS_REASON_SELECTOR))
        .debug_selector(|| BOUNDS_REASON_SELECTOR.to_string())
        .flex_none()
        .child(meta(format!("{SUBMIT_LABEL} · {BOUNDS_REASON}")))
}

/// Create button: primary, disabled while pending or over bounds.
fn submit_button(disabled: bool, ui: &mut Ui) -> Stateful<Div> {
    let enabled = !disabled;
    let button = styled_button(
        SUBMIT_SCOPE,
        SUBMIT_LABEL,
        ButtonVariant::Primary,
        row::ROW_MD,
        enabled,
        ui,
    );
    if enabled {
        button.on_click(ui.cx.listener(|view, _: &ClickEvent, _, cx| {
            view.submit_project_create(cx);
        }))
    } else {
        button
    }
}
