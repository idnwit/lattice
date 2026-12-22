//! Composing text and the platform input registration of text targets
//! (`13-input-methods.md` IME-9 to IME-11).

use gpui::{
    Bounds, Div, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels, Styled,
    canvas, div, px,
};

use crate::describe::terminal::{CursorDesc, TerminalDesc};
use crate::render::Ui;
use crate::render::style::typed;
use crate::tokens::{TypeStyle, color, font};
use crate::view::ime::TextTarget;
use crate::view::ime_handler::DeckInput;
use crate::view::terminal_state::TerminalInputTarget;

/// Selector of the composing text.
pub(crate) const COMPOSITION_SELECTOR: &str = "ime:composition";

/// Registers platform text input for `target` while `handle` is focused; its
/// bounds are the insertion point.
fn anchor(target: TextTarget, handle: FocusHandle, ui: &mut Ui) -> impl IntoElement {
    let view = ui.cx.entity();
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, cx| {
            if !handle.is_focused(window) {
                return;
            }
            view.update(cx, |view, _| {
                view.text_target_painted(&target, bounds, window)
            });
            let input = DeckInput::new(view.clone(), target, bounds);
            window.handle_input(&handle, input, cx);
        },
    )
    .absolute()
    .inset_0()
}

fn composing_text(text: Div) -> Div {
    text.flex_none()
        .whitespace_nowrap()
        .underline()
        .debug_selector(|| COMPOSITION_SELECTOR.to_owned())
}

/// The insertion point of a focused text field: input registration, composing
/// text, then `caret`.
fn field_tail(scope: &str, handle: &FocusHandle, style: TypeStyle, caret: Div, ui: &mut Ui) -> Div {
    let text = ui.composing(scope).map(str::to_owned);
    let target = TextTarget::Draft(scope.to_owned());
    let point = div()
        .relative()
        .flex_none()
        .w(px(0.0))
        .h(px(style.line))
        .child(anchor(target, handle.clone(), ui));
    div()
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .child(point)
        .children(text.map(|text| composing_text(typed(text, style, color::FG))))
        .child(caret)
}

/// The insertion point of a field as the children before and after its text:
/// before the placeholder when the field is empty. Empty without focus.
pub(crate) fn caret_slots(
    is_empty: bool,
    focused: bool,
    scope: &str,
    handle: &FocusHandle,
    style: TypeStyle,
    ui: &mut Ui,
    caret: fn() -> Div,
) -> (Option<Div>, Option<Div>) {
    let tail = focused.then(|| field_tail(scope, handle, style, caret(), ui));
    if is_empty { (tail, None) } else { (None, tail) }
}

/// The input point of a terminal: a cell at the cursor, with the composing
/// text drawn from it.
pub(crate) fn terminal_layer(
    target: &TerminalInputTarget,
    terminal: &TerminalDesc,
    handle: &FocusHandle,
    ui: &mut Ui,
) -> Div {
    let (left, top) = cursor_origin(&terminal.cursor, terminal);
    let text = handle
        .is_focused(ui.window)
        .then(|| ui.composing(&target.scope).map(str::to_owned))
        .flatten();
    let cell = div()
        .relative()
        .w(px(terminal.cell_w))
        .h(px(terminal.cell_h))
        .child(anchor(
            TextTarget::Terminal(target.clone()),
            handle.clone(),
            ui,
        ));
    let text = text.map(|text| {
        composing_text(div())
            .absolute()
            .top_0()
            .left_0()
            .h(px(terminal.cell_h))
            .bg(color::BG_0)
            .text_color(color::FG)
            .font_family(font::MONO)
            .text_size(px(terminal.font_size as f32))
            .line_height(px(terminal.cell_h))
            .child(text)
    });
    div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .child(cell)
        .children(text)
}

fn cursor_origin(cursor: &CursorDesc, terminal: &TerminalDesc) -> (f32, f32) {
    let col = cursor.col.min(terminal.cols.saturating_sub(1));
    let row = cursor.row.min(terminal.rows.saturating_sub(1));
    (col as f32 * terminal.cell_w, row as f32 * terminal.cell_h)
}
