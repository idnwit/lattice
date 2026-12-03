//! Worker views: the rail, the Add worker dialog, and the unpaired workspace
//! (specs/01-pairing.md, UI; patterns.md › Add worker).

use std::rc::Rc;

use lattice_deck_ui::components::{
    ActionState, AddWorkerActions, ButtonKind, add_worker_dialog, button, rail_settings,
    worker_rail,
};
use lattice_deck_ui::style::body;
use lattice_deck_ui::tokens::{color, row, space};
use nsh_core::prelude::*;

use crate::pairing::Pairing;
use crate::status::{LinkState, rail_items};

/// The rail's Settings button (specs/10-settings.md, rules 17–18).
#[derive(Clone)]
pub(crate) struct Gear {
    /// The Settings tab shows.
    pub(crate) active: Memo<bool>,
    /// Opens or focuses the Settings tab.
    pub(crate) on_open: Rc<dyn Fn()>,
}

/// The worker rail: one entry per paired worker, a press makes it active, `+` opens Add
/// worker, the gear at the bottom opens Settings (specs/01-pairing.md, UI rules 1, 10–12).
pub(crate) fn rail(link: Signal<LinkState>, pairing: Pairing, gear: Gear) -> View {
    view().flex_none().child(dynamic(move || {
        let items = pairing
            .workers
            .with(|w| pairing.active.with(|a| link.with(|l| rail_items(w, a, l))));
        let open = Rc::clone(&gear.on_open);
        // M1 has no agents: no waiting badge.
        worker_rail(
            &items,
            false,
            move |i| pairing.select(i),
            move || pairing.open(),
        )
        .flex_1()
        .child(rail_settings(gear.active.get(), move || open()))
    }))
}

/// The Add worker dialog while it shows.
pub(crate) fn dialog(pairing: Pairing) -> AnyElement {
    let actions = AddWorkerActions {
        on_copy: Rc::new(move || pairing.copy()),
        on_close: Rc::new(move || pairing.close()),
        on_renew: Rc::new(move || pairing.renew()),
        // The clipboard answer is async; the result line stays idle until it is wired.
        copy: ActionState::new(),
    };
    dynamic(move || {
        pairing
            .dialog
            .with(|d| d.shown().then(|| add_worker_dialog(&d.view(), &actions)))
    })
}

/// The workspace with no paired worker (specs/01-pairing.md, UI rule 8).
pub(crate) fn no_worker(pairing: Pairing) -> View {
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(px(space::SP_3))
        .bg(color::BG_0)
        .child(body("No worker yet.", color::FG_MUTED))
        .child(
            button(ButtonKind::Primary, "Add worker", None, row::ROW_MD)
                .on_press(move |_: &PressEvent| pairing.open()),
        )
}
