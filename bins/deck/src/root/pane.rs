//! One pane of the deck's workspace: frame, header, close confirmation, its content (a
//! view tree or a message), and its input notice (specs/features/workspaces-sessions.md, Behavior 16–17;
//! specs/core/01-connectivity.md › Input notice).

use std::rc::Rc;

use lattice_deck_ui::components::Status;
use lattice_deck_ui::style::{body, meta};
use lattice_deck_ui::tokens::{color, row, space};
use lattice_deck_ui::workspace::{
    Confirm, PaneHeader, app_picker, confirm_card, pane_frame, pane_header_with_mode,
};
use nsh_core::prelude::*;

use super::{Deck, apps};
use crate::workspace::{Content, Pane, Workspace};

/// Code shown on the pane of a `failed` instance (specs/features/workspaces-sessions.md, Behavior 17).
pub(super) const INSTANCE_FAILED: &str = "instance.failed";

pub(super) fn pane_status(c: &Content) -> Status {
    match c {
        Content::Failed { .. } | Content::Live { failed: true, .. } => Status::Error,
        Content::Picker | Content::Starting(_) | Content::Settings => Status::Idle,
        Content::Live { .. } | Content::Closing { .. } => Status::Online,
    }
}

pub(super) fn title(c: &Content) -> String {
    match c {
        Content::Picker => "empty".to_owned(),
        Content::Settings => "settings".to_owned(),
        Content::Starting(app)
        | Content::Live { app, .. }
        | Content::Closing { app, .. }
        | Content::Failed { app, .. } => app.name.to_lowercase(),
    }
}

/// One pane: frame, header, the close confirmation when asked, and its content.
pub(super) fn pane_view(
    deck: Deck,
    pane: &Pane,
    focused: bool,
    confirming: bool,
    mobile: bool,
) -> View {
    let id = pane.id;
    let header = header(pane, focused);
    let height = if mobile { row::ROW_TOUCH } else { row::ROW_SM };
    pane_frame(&id.to_string(), focused)
        .on_press(move |_: &PressEvent| deck.ws(|w| w.focus(id)))
        .child(pane_header_with_mode(&header, pane.mode, move |i| {
            deck.ws(|w| w.set_mode(id, i));
        }))
        .when(confirming, |v| {
            v.child(confirm_card(Confirm {
                title: format!("Close pane {id}?"),
                detail: "The instance stops and its history is deleted.".to_owned(),
                action: "Close".to_owned(),
                height,
                on_confirm: Rc::new(move || deck.confirm()),
                on_cancel: Rc::new(move || deck.ws(Workspace::cancel_close)),
            }))
        })
        .child(content(deck, pane, focused, mobile))
        .when_some(live_iid(&pane.content), |v, iid| {
            let notices = deck.shared.notices;
            v.child(crate::notice::pane_notice(notices, iid, mobile, move |i| {
                deck.dismiss(i);
            }))
        })
}

/// The instance a pane shows, once live.
fn live_iid(c: &Content) -> Option<u64> {
    match c {
        Content::Live { iid, .. } | Content::Closing { iid, .. } => Some(*iid),
        _ => None,
    }
}

/// The header of `pane`: state glyph, title, and a note for a transient or failed state.
pub(super) fn header(pane: &Pane, focused: bool) -> PaneHeader {
    let mut header = PaneHeader::new(
        pane.id.to_string(),
        pane_status(&pane.content),
        title(&pane.content),
    );
    header.focused = focused;
    header.context = "local".to_owned();
    header.note = match &pane.content {
        Content::Starting(_) => Some("starting".to_owned()),
        Content::Closing { .. } => Some("closing".to_owned()),
        Content::Failed { code, .. } => Some(code.clone()),
        Content::Live { failed: true, .. } => Some(INSTANCE_FAILED.to_owned()),
        _ => None,
    };
    header
}

/// The body of a pane that shows a message instead of a view tree, if it is one.
pub(super) fn notice(c: &Content) -> Option<View> {
    match c {
        Content::Starting(app) => Some(note(&format!("Starting {}…", app.name), None)),
        Content::Failed { app, code } => {
            Some(note(&format!("{} did not start", app.name), Some(code)))
        }
        // Behavior 17: the instance stays until the user closes the pane.
        Content::Live {
            app, failed: true, ..
        } => Some(note(&format!("{} failed", app.name), Some(INSTANCE_FAILED))),
        _ => None,
    }
}

fn content(deck: Deck, pane: &Pane, focused: bool, mobile: bool) -> View {
    let id = pane.id;
    if let Some(v) = notice(&pane.content) {
        return v;
    }
    match &pane.content {
        Content::Picker => {
            let height = if mobile { row::ROW_TOUCH } else { row::ROW_MD };
            app_picker(&apps(), height, move |app| deck.pick(id, &app))
        }
        // The root draws the Settings tab itself (`crate::settings`).
        Content::Starting(_) | Content::Failed { .. } | Content::Settings => view(),
        Content::Live { iid, .. } | Content::Closing { iid, .. } => {
            let (iid, trees) = (*iid, deck.shared.trees);
            let tree = move || trees.with(|m| m.get(&iid).cloned().unwrap_or_default());
            let on_event = Rc::new(move |event| {
                deck.event(iid, event);
            });
            crate::interp::tree_view(tree, focused, on_event)
        }
    }
}

/// A centered message, with a code under it.
fn note(text: &str, code: Option<&str>) -> View {
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(px(space::SP_2))
        .bg(color::BG_0)
        .child(body(text.to_owned(), color::FG_MUTED))
        .when_some(code, |v, c| v.child(meta(c.to_owned())))
}
