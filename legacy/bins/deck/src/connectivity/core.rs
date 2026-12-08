//! The connectivity owner's state, sans-IO (specs/features/settings.md, rules 24–25 and
//! Connectivity (deck); verification.md › Sans-IO cores).
//!
//! [`ConnCore`] takes the user's commands and the file and transport results, and answers
//! with [`Effect`]s: the shell ([`super`]) writes the file off the engine thread and calls the
//! deck transport, and feeds each result back. It holds the settings as applied and each
//! row's error. The deck has no relay setting and no relay Status block (D66).

use lattice_deck_core::{DeckSettings, Scope, Setting};

use crate::settings::model::{FieldError, Key, RowErrors, reset};

/// A user action on the Connectivity page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConnCmd {
    /// The direct switch of `scope`.
    Direct(Scope, bool),
    /// `↺` on `key` in `scope`.
    Reset(Scope, Key),
    /// The scope switch moved: the errors of the other scope go.
    ClearErrors,
}

/// What the shell does for the core; each answer goes back to the method named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Write `value` to `scope` of `deck/settings.toml`, then reread it:
    /// [`ConnCore::written`].
    Write(Scope, Setting),
    /// Turn direct paths on or off.
    SetDirect(bool),
}

/// The deck transport, as the core knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NetState {
    /// Binding at start.
    Binding,
    /// Bound.
    Bound,
    /// The bind failed with this code.
    Failed(String),
}

/// The owner's state. No I/O, no clock.
pub(crate) struct ConnCore {
    /// The settings as last read.
    settings: DeckSettings,
    net: NetState,
    errors: RowErrors,
}

impl ConnCore {
    /// The owner with `settings` as read at start.
    pub(crate) fn new(settings: DeckSettings) -> Self {
        Self {
            settings,
            net: NetState::Binding,
            errors: RowErrors::default(),
        }
    }

    /// The settings as last read.
    pub(crate) fn settings(&self) -> &DeckSettings {
        &self.settings
    }

    /// Each row's last error.
    pub(crate) fn errors(&self) -> RowErrors {
        self.errors
    }

    /// The deck transport's state.
    pub(crate) fn net(&self) -> &NetState {
        &self.net
    }

    /// The transport is bound with `direct` as read then. An edit made while it bound
    /// applies now.
    pub(crate) fn bound(&mut self, direct: bool) -> Vec<Effect> {
        self.net = NetState::Bound;
        if direct == self.settings.direct() {
            Vec::new()
        } else {
            vec![Effect::SetDirect(self.settings.direct())]
        }
    }

    /// The bind failed with `code`: nothing applies until a restart.
    pub(crate) fn bind_failed(&mut self, code: String) {
        self.net = NetState::Failed(code);
    }

    /// One user action.
    pub(crate) fn on_cmd(&mut self, cmd: ConnCmd) -> Vec<Effect> {
        match cmd {
            ConnCmd::Direct(scope, on) => vec![Effect::Write(scope, Setting::Direct(on))],
            ConnCmd::Reset(scope, key) => {
                vec![Effect::Write(scope, reset(&self.settings, scope, key))]
            }
            ConnCmd::ClearErrors => {
                self.errors = RowErrors::default();
                Vec::new()
            }
        }
    }

    /// The write of `key` ended: the file as reread, or why it was not stored (rule 25).
    pub(crate) fn written(
        &mut self,
        key: Key,
        result: Result<DeckSettings, FieldError>,
    ) -> Vec<Effect> {
        let slot = match key {
            Key::Direct => &mut self.errors.direct,
        };
        match result {
            Ok(settings) => {
                *slot = None;
                self.reload(settings)
            }
            Err(e) => {
                *slot = Some(e);
                Vec::new()
            }
        }
    }

    /// The file as reread: a changed resolved `direct` applies live.
    fn reload(&mut self, settings: DeckSettings) -> Vec<Effect> {
        let old = std::mem::replace(&mut self.settings, settings);
        if old.direct() != self.settings.direct() && self.net == NetState::Bound {
            vec![Effect::SetDirect(self.settings.direct())]
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests;
