//! The Add worker dialog as data (specs/core/01-connectivity.md, Data › Pairing states (deck popup),
//! UI rules 2–7; patterns.md › Add worker). Sans-IO: the pairing task ([`crate::pairing`])
//! reports the dial's result to it, the views draw [`AddWorkerDialog::view`].
//!
//! Each dial has a generation. A report for an older generation is ignored.

use lattice_deck_core::PairPhase;
use lattice_deck_ui::components::{AddWorker, Status};

/// The dialog: shown or hidden, and the state of its one dial.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AddWorkerDialog {
    shown: bool,
    generation: u64,
    phase: Option<PairPhase>,
}

impl AddWorkerDialog {
    /// `+`: shows the dialog. A dialog that paired starts over; a dial in flight and an
    /// error stay (UI rule 3).
    pub(crate) fn open(&mut self) {
        self.shown = true;
        if matches!(self.phase, Some(PairPhase::Paired(_))) {
            self.phase = None;
        }
    }

    /// Close or `Escape`: hides the dialog; a dial in flight continues (UI rule 3).
    pub(crate) fn close(&mut self) {
        self.shown = false;
    }

    /// `Add` with a dial to start: `Some(generation)`. `None` while a dial runs or after
    /// `paired`.
    pub(crate) fn add(&mut self) -> Option<u64> {
        let mut phase = self.phase.clone().unwrap_or(PairPhase::Idle);
        if !phase.begin() {
            return None;
        }
        self.phase = Some(phase);
        self.generation = self.generation.saturating_add(1);
        Some(self.generation)
    }

    /// The dial of `generation` ended with the worker's name or an error code.
    pub(crate) fn finish(&mut self, generation: u64, result: Result<String, String>) {
        if generation != self.generation {
            return;
        }
        if let Some(phase) = self.phase.as_mut() {
            phase.finish(result);
        }
    }

    /// True while the dialog shows.
    pub(crate) fn shown(&self) -> bool {
        self.shown
    }

    /// What the dialog draws: glyph + text per patterns.md › Add worker; nothing while idle.
    pub(crate) fn view(&self) -> AddWorker {
        let status = match &self.phase {
            None | Some(PairPhase::Idle) => None,
            Some(PairPhase::Dialing) => Some((Status::Waiting, "pairing with worker…".to_owned())),
            Some(PairPhase::Paired(name)) => Some((Status::Online, format!("paired · {name}"))),
            Some(PairPhase::Ended(code)) => Some((Status::Error, code.clone())),
        };
        AddWorker { status }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(d: &AddWorkerDialog) -> Option<(Status, String)> {
        d.view().status
    }

    /// Data › Pairing states (deck popup).
    #[test]
    fn the_dialog_follows_the_pairing_states() {
        let mut d = AddWorkerDialog::default();
        d.open();
        assert!(d.shown());
        assert_eq!(shown(&d), None, "idle shows no status");
        let g = d.add().expect("Add starts a dial");
        assert_eq!(
            shown(&d),
            Some((Status::Waiting, "pairing with worker…".to_owned()))
        );
        assert_eq!(d.add(), None, "no second Add while dialing");
        d.finish(g, Ok("build-01".to_owned()));
        assert_eq!(
            shown(&d),
            Some((Status::Online, "paired · build-01".to_owned()))
        );
        assert_eq!(d.add(), None, "paired is terminal");
    }

    /// An error stays with the paste field, and `Add` dials again.
    #[test]
    fn an_error_shows_its_code_and_add_dials_again() {
        let mut d = AddWorkerDialog::default();
        let g = d.add().unwrap();
        d.finish(g, Err("pair.denied".to_owned()));
        assert_eq!(shown(&d), Some((Status::Error, "pair.denied".to_owned())));
        assert!(d.add().is_some());
    }

    /// UI rule 3: closing hides the dialog, and the dial goes on.
    #[test]
    fn a_dial_continues_while_the_dialog_is_hidden() {
        let mut d = AddWorkerDialog::default();
        d.open();
        let g = d.add().unwrap();
        d.close();
        assert!(!d.shown());
        d.finish(g, Ok("w".to_owned()));
        d.open();
        assert_eq!(shown(&d), None, "a paired dialog starts over");
    }

    /// A report of an older dial is stale.
    #[test]
    fn a_stale_generation_is_ignored() {
        let mut d = AddWorkerDialog::default();
        let old = d.add().unwrap();
        d.finish(old, Err("pair.timeout".to_owned()));
        let new = d.add().unwrap();
        d.finish(old, Ok("late".to_owned()));
        assert_eq!(
            shown(&d),
            Some((Status::Waiting, "pairing with worker…".to_owned()))
        );
        d.finish(new, Ok("w".to_owned()));
        assert_eq!(shown(&d), Some((Status::Online, "paired · w".to_owned())));
    }
}
