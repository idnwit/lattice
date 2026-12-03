//! The Settings tab: the Connectivity page over the connectivity owner
//! (specs/10-settings.md, rules 16–31b; specs/02-connectivity.md › Relay status).
//!
//! The view holds only UI state: the scope switch. Every action goes to the owner's queue
//! ([`crate::connectivity`]); the page draws what the owner publishes, with the active
//! worker's link as the peer chip ([`model::status_view`]). `⌘⇧S`, `⌘⇧T` and `⌘⇧R` bind
//! while the tab shows (specs/09-keyboard.md › Settings).

pub(crate) mod model;
pub(crate) mod text;

use std::rc::Rc;

use lattice_deck_ui::components::ActionState;
use lattice_deck_ui::settings::{
    ConnectivityActions, EditScope, StatusView, TestState, connectivity_page, settings_tab,
};
use nsh_core::prelude::*;

use crate::connectivity::{ConnCmd, ConnShared, ConnTx};
use crate::status::LinkState;
use model::{Key, rows_of, scope_of, status_view};

/// Toggle scope: User ⇄ This deck (specs/09-keyboard.md › Settings).
const SCOPE_KEY: &str = "mod+shift+s";
/// `Test relay` (specs/09-keyboard.md › Settings).
const TEST_KEY: &str = "mod+shift+t";
/// `Re-pin` (specs/09-keyboard.md › Settings; proposed).
const REPIN_KEY: &str = "mod+shift+r";

/// What the Settings tab reads and writes. `Copy`.
#[derive(Clone, Copy)]
pub(crate) struct SettingsUi {
    /// The scope edits write to (rule 21).
    pub(crate) scope: Signal<EditScope>,
    /// What the connectivity owner publishes.
    pub(crate) conn: ConnShared,
    /// The active worker's link, for the peer chip.
    pub(crate) link: Signal<LinkState>,
    /// The owner's queue.
    pub(crate) tx: Stored<ConnTx>,
}

impl SettingsUi {
    fn send(self, cmd: ConnCmd) {
        self.tx.with(|tx| tx.send(cmd));
    }

    /// `cmd` for the selected scope.
    fn scoped(self, cmd: impl Fn(lattice_deck_core::Scope) -> ConnCmd) {
        self.send(cmd(scope_of(self.scope.get_untracked())));
    }

    fn actions(self) -> ConnectivityActions {
        ConnectivityActions {
            on_test: Rc::new(move || self.send(ConnCmd::Test)),
            on_relay: Rc::new(move |t: String| self.scoped(|s| ConnCmd::Relay(s, t.clone()))),
            on_reset_relay: Rc::new(move || self.scoped(|s| ConnCmd::Reset(s, Key::Relay))),
            on_repin: Rc::new(move || self.send(ConnCmd::Repin)),
            on_direct: Rc::new(move |on: bool| self.scoped(|s| ConnCmd::Direct(s, on))),
            on_reset_direct: Rc::new(move || self.scoped(|s| ConnCmd::Reset(s, Key::Direct))),
            // The owner's answer to Re-pin is not wired yet; the result line stays idle.
            repin_result: ActionState::new(),
        }
    }

    /// The scope switch: another scope's rows start with no error.
    fn pick_scope(self, scope: EditScope) {
        if self.scope.get_untracked() != scope {
            self.scope.set(scope);
            self.send(ConnCmd::ClearErrors);
        }
    }

    /// The Status block now; empty until the owner published one.
    fn status(self) -> StatusView {
        let block = self.conn.block.get();
        let link = self.link.get();
        match block {
            Some(block) => status_view(&block, &link),
            None => StatusView {
                rows: Vec::new(),
                peers: Vec::new(),
                notice: None,
                test: TestState::NoRelay,
            },
        }
    }
}

/// The Settings tab on its Connectivity page (rule 22 lists the other sections).
pub(crate) fn settings_view(ui: SettingsUi) -> View {
    on_key(SCOPE_KEY, move |_| {
        let other = match ui.scope.get_untracked() {
            EditScope::User => EditScope::Device,
            EditScope::Device => EditScope::User,
        };
        ui.pick_scope(other);
    });
    on_key(TEST_KEY, move |_| ui.send(ConnCmd::Test));
    on_key(REPIN_KEY, move |_| ui.send(ConnCmd::Repin));
    let status = signal(ui.status());
    let rows =
        signal(ui.conn.settings.with_untracked(|s| {
            rows_of(s, ui.scope.get_untracked(), ui.conn.errors.get_untracked())
        }));
    effect(move || status.set(ui.status()));
    effect(move || {
        let (scope, errors) = (ui.scope.get(), ui.conn.errors.get());
        rows.set(ui.conn.settings.with(|s| rows_of(s, scope, errors)));
    });
    let actions = ui.actions();
    settings_tab(
        ui.scope,
        move || connectivity_page(status, rows, actions.clone()),
        Rc::new(move |s| ui.pick_scope(s)),
    )
}
