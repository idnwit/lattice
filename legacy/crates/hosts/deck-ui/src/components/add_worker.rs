//! The Add worker dialog (patterns.md › Add worker; specs/core/01-connectivity.md, UI rules 2–7; D66):
//! a paste field for the connect info, `Add`, and a status line.

use std::rc::Rc;

use nsh_core::prelude::*;

use super::controls::{ButtonKind, button};
use super::glyph::{Status, state_glyph};
use crate::settings::text_field;
use crate::style::{HAIRLINE, body, hrow, meta, spacer, typed};
use crate::tokens::{color, radius, row, space, typo};

/// Dialog width (patterns.md › Add worker: 480px).
const DIALOG_W: f32 = 480.0;
/// Stacking order of dialogs: above menus and the tab bar.
pub(crate) const DIALOG_Z: i32 = 20;
/// Keystroke that closes the dialog.
const CLOSE_KEY: &str = "escape";

/// What the Add worker dialog shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddWorker {
    /// Status glyph and text (`pairing with worker…`, `paired · build-01`, an error code);
    /// `None` while idle.
    pub status: Option<(Status, String)>,
}

/// The dialog's handlers.
#[derive(Clone)]
pub struct AddWorkerActions {
    /// `Add` pressed, or Enter in the paste field: the text as pasted.
    pub on_add: Rc<dyn Fn(String)>,
    /// Close pressed or `Escape`.
    pub on_close: Rc<dyn Fn()>,
}

/// Add worker dialog over the workspace: `bg/1` + `line/strong`, 480 wide, `r/6`.
///
/// `draft` holds the pasted text; the caller keeps it, so it survives a redraw. Absolute and
/// centered in its nearest `relative` parent. Binds `Escape` to close while it lives.
pub fn add_worker_dialog(
    dialog: &AddWorker,
    actions: &AddWorkerActions,
    draft: Signal<String>,
) -> View {
    let close = actions.on_close.clone();
    on_key(CLOSE_KEY, move |_| close());
    let on_add = actions.on_add.clone();
    let on_enter = actions.on_add.clone();
    view()
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .right(px(0.0))
        .bottom(px(0.0))
        .items_center()
        .justify_center()
        .z_index(DIALOG_Z)
        .child(
            view()
                .w(px(DIALOG_W))
                .gap(px(space::SP_3))
                .p(px(space::SP_4))
                .rounded(px(radius::R_6))
                .border(px(HAIRLINE))
                .border_color(color::LINE_STRONG)
                .bg(color::BG_1)
                .role(AccessibilityRole::Dialog)
                .label("Add worker")
                .child(header(actions.on_close.clone()))
                .child(body(
                    "Paste the connect info from `lattice pair` on the worker:",
                    color::FG_MUTED,
                ))
                .child(
                    hrow(space::SP_2)
                        .child(text_field(
                            "Connect info",
                            draft,
                            || false,
                            move |t| on_enter(t),
                        ))
                        .child(
                            button(ButtonKind::Primary, "Add", None, row::ROW_MD)
                                .flex_none()
                                .on_press(move |_: &PressEvent| on_add(draft.get_untracked())),
                        ),
                )
                .when_some(dialog.status.as_ref(), |v, (status, text)| {
                    v.child(
                        hrow(space::SP_2)
                            .child(state_glyph(*status))
                            .child(meta(text.clone()).text_color(color::FG_MUTED)),
                    )
                }),
        )
}

fn header(on_close: Rc<dyn Fn()>) -> View {
    let title = typed(text("Add worker"), typo::HEADING).text_color(color::FG);
    hrow(space::SP_2).child(title).child(spacer()).child(
        hrow(0.0)
            .justify_center()
            .size(px(row::ROW_SM))
            .rounded(px(radius::R_3))
            .role(AccessibilityRole::Button)
            .label("Close")
            .hover(|s| s.bg(color::BG_2))
            .on_press(move |_: &PressEvent| on_close())
            .child(body("×", color::FG_MUTED)),
    )
}
