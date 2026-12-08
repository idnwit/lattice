//! Link states: the `stalled` glyph and text on the rail, the status bar, the mobile app bar
//! and the Link chip, and the Link notice on desktop and mobile (canvas: "Desktop — Add
//! worker · invite flow · no worker · link states", frames 7–8; "Mobile — Terminal · link
//! stalled → lost"; specs/core/01-connectivity.md › Link states, Input notice).
//!
//! `LATTICE_GALLERY=link cargo run -p lattice-deck-ui --example gallery`.

use std::rc::Rc;

use lattice_deck_ui::components::{
    AppBar, LinkNotice, RailItem, Status, app_bar, link_chip, link_indicator, link_notice,
    status_bar, worker_rail,
};
use lattice_deck_ui::tokens::color;
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;

/// The fixture inputs (canvas frames 7–8).
const INPUTS: &str = "git status · cargo build";

/// Root: every link state piece in one window.
#[component]
pub fn LinkGallery() -> impl IntoElement {
    lattice_deck_ui::fonts::register();
    app_window()
        .id("main")
        .title("Lattice · link states")
        .default_size(super::opening_size())
        .content(screen)
}

fn screen() -> View {
    super::bring_to_front();
    let dismissed = signal(0u32);
    let rail = vec![RailItem {
        mono: "B1".to_owned(),
        status: Some(Status::Waiting),
        selected: true,
    }];
    view()
        .flex_1()
        .bg(color::BG_0)
        .child(
            view()
                .flex_1()
                .flex_row()
                .child(worker_rail(&rail, false, |_| {}, || {}))
                .child(panes(dismissed)),
        )
        .child(
            status_bar()
                .child(link_indicator(
                    Status::Waiting,
                    "build-01 · stalled · relay",
                ))
                .child(link_chip(Status::Waiting, "stalled · relay"))
                .child(dynamic(move || {
                    text(format!("dismissed {}", dismissed.get()))
                })),
        )
}

/// Desktop notice in flight (frame 7), then the mobile app bar and lost notice (mobile).
fn panes(dismissed: Signal<u32>) -> View {
    let in_flight = LinkNotice {
        status: Status::Waiting,
        text: "stalled · 2 inputs in flight · arrives in order when the link recovers".to_owned(),
        inputs: INPUTS.to_owned(),
        dismiss: false,
    };
    let lost = LinkNotice {
        status: Status::Error,
        text: "link lost · 2 inputs not delivered · not resent".to_owned(),
        inputs: INPUTS.to_owned(),
        dismiss: true,
    };
    let bar = AppBar {
        title: "api-server".to_owned().into_reactive(),
        status: Status::Waiting,
        link: "build-01 · stalled · relay".to_owned(),
        ports: 0,
        on_menu: Rc::new(|| {}),
        on_tools: Rc::new(|| {}),
    };
    view()
        .flex_1()
        .min_w(px(0.0))
        .child(view().flex_1())
        .child(link_notice(&in_flight, false, || {}))
        .child(app_bar(bar))
        .child(link_notice(&lost, true, move || {
            dismissed.update(|n| *n += 1)
        }))
}
