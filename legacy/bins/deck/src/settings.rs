//! The Settings tab: the Connectivity page over the connectivity owner
//! (specs/features/settings.md, rules 16–25).
//!
//! The view holds only UI state: the scope switch. Every action goes to the owner's queue
//! ([`crate::connectivity`]); the page draws what the owner publishes. `⌘⇧S` binds while the
//! tab shows (specs/ui/keyboard.md › Settings).

pub(crate) mod model;
pub(crate) mod text;

use std::rc::Rc;

use lattice_deck_ui::settings::{ConnectivityActions, EditScope, connectivity_page, settings_tab};
use nsh_core::prelude::*;

use crate::connectivity::{ConnCmd, ConnShared, ConnTx};
use model::{Key, rows_of, scope_of};

/// Toggle scope: User ⇄ This deck (specs/ui/keyboard.md › Settings).
const SCOPE_KEY: &str = "mod+shift+s";

/// What the Settings tab reads and writes. `Copy`.
#[derive(Clone, Copy)]
pub(crate) struct SettingsUi {
    /// The scope edits write to (rule 21).
    pub(crate) scope: Signal<EditScope>,
    /// What the connectivity owner publishes.
    pub(crate) conn: ConnShared,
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
            on_direct: Rc::new(move |on: bool| self.scoped(|s| ConnCmd::Direct(s, on))),
            on_reset_direct: Rc::new(move || self.scoped(|s| ConnCmd::Reset(s, Key::Direct))),
        }
    }

    /// The scope switch: another scope's rows start with no error.
    fn pick_scope(self, scope: EditScope) {
        if self.scope.get_untracked() != scope {
            self.scope.set(scope);
            self.send(ConnCmd::ClearErrors);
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
    let rows =
        signal(ui.conn.settings.with_untracked(|s| {
            rows_of(s, ui.scope.get_untracked(), ui.conn.errors.get_untracked())
        }));
    effect(move || {
        let (scope, errors) = (ui.scope.get(), ui.conn.errors.get());
        rows.set(ui.conn.settings.with(|s| rows_of(s, scope, errors)));
    });
    let actions = ui.actions();
    settings_tab(
        ui.scope,
        move || connectivity_page(rows, actions.clone()),
        Rc::new(move |s| ui.pick_scope(s)),
    )
}
