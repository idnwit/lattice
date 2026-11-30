//! The Add worker dialog as data (specs/01-pairing.md, Data › Invite states, UI rules 2–7;
//! patterns.md › Add worker). Sans-IO: the pairing task ([`crate::pairing`]) reports the
//! invite's phase to it, the views draw [`InviteDialog::view`].
//!
//! Each invite has a generation. A report for an older generation is ignored: `New invite`
//! replaced that invite.

use lattice_deck_core::{EXPIRED, INVITE_TTL, InvitePhase};
use lattice_deck_ui::components::{AddWorker, Status};

/// `echo <code> | lattice add-deck`. Holds the pairing secret: `Debug` redacts it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct InviteCommand(pub(crate) String);

impl std::fmt::Debug for InviteCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("InviteCommand(<redacted>)")
    }
}

/// The dialog: shown or hidden, and the one invite (rule 1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct InviteDialog {
    shown: bool,
    generation: u64,
    command: Option<InviteCommand>,
    /// `None` before the first invite.
    phase: Option<InvitePhase>,
}

impl InviteDialog {
    /// `+`: shows the dialog. `Some(generation)` when a new invite must be made; `None` when
    /// the open one is still registering or waiting (UI rule 2).
    pub(crate) fn open(&mut self) -> Option<u64> {
        self.shown = true;
        match self.phase {
            Some(InvitePhase::Registering | InvitePhase::Waiting) => None,
            _ => Some(self.next()),
        }
    }

    /// Close or `Escape`: hides the dialog; the invite stays open (UI rule 3).
    pub(crate) fn close(&mut self) {
        self.shown = false;
    }

    /// `New invite`: `Some(generation)` to make, next to a `Waiting` invite or once the
    /// invite ended (UI rule 6). It replaces the invite.
    pub(crate) fn renew(&mut self) -> Option<u64> {
        self.renewable().then(|| self.next())
    }

    fn renewable(&self) -> bool {
        matches!(
            self.phase,
            Some(InvitePhase::Waiting | InvitePhase::Ended(_))
        )
    }

    /// The invite of `generation` is now `phase`; `command` while it is `Waiting`.
    pub(crate) fn update(
        &mut self,
        generation: u64,
        phase: InvitePhase,
        command: Option<InviteCommand>,
    ) {
        // `Paired` is terminal for its generation: a late `Ended` (TTL, owner gone) is stale.
        let paired = matches!(self.phase, Some(InvitePhase::Paired(_)));
        if generation == self.generation && !paired {
            self.command = command.filter(|_| phase == InvitePhase::Waiting);
            self.phase = Some(phase);
        }
    }

    /// The current invite paired with `worker` (the server holds only the current one).
    pub(crate) fn paired(&mut self, worker: String) {
        self.update(self.generation, InvitePhase::Paired(worker), None);
    }

    /// Starts a new invite: the old one's reports no longer apply.
    fn next(&mut self) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.command = None;
        self.phase = Some(InvitePhase::Registering);
        self.generation
    }

    /// True while the dialog shows.
    pub(crate) fn shown(&self) -> bool {
        self.shown
    }

    /// The command to copy, while the invite can pair.
    pub(crate) fn command(&self) -> Option<&InviteCommand> {
        self.command.as_ref()
    }

    /// What the dialog draws: glyph + text per patterns.md › Add worker and Data › Invite
    /// states. There is no `pairing…` state (UI rule 4).
    pub(crate) fn view(&self) -> AddWorker {
        let (status, status_text) = match &self.phase {
            None | Some(InvitePhase::Registering) => (Status::Idle, "registering…".to_owned()),
            Some(InvitePhase::Waiting) => (Status::Waiting, "waiting for worker…".to_owned()),
            Some(InvitePhase::Paired(name)) => (Status::Online, format!("paired · {name}")),
            Some(InvitePhase::Ended(code)) if code == EXPIRED => {
                (Status::Offline, "expired".to_owned())
            }
            Some(InvitePhase::Ended(code)) => (Status::Error, code.clone()),
        };
        AddWorker {
            command: self.command.as_ref().map(|c| c.0.clone()),
            status,
            status_text,
            renew: self.renewable(),
            ttl_mins: INVITE_TTL.as_secs() / 60,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd() -> InviteCommand {
        InviteCommand("echo lattice1:abc | lattice add-deck".to_owned())
    }

    /// A dialog whose first invite is waiting.
    fn waiting() -> (InviteDialog, u64) {
        let mut d = InviteDialog::default();
        let g = d.open().expect("the first open makes an invite");
        d.update(g, InvitePhase::Waiting, Some(cmd()));
        (d, g)
    }

    fn shown(d: &InviteDialog) -> (Status, String, bool, bool) {
        let v = d.view();
        (v.status, v.status_text, v.command.is_some(), v.renew)
    }

    fn s(st: Status, t: &str, cmd: bool, renew: bool) -> (Status, String, bool, bool) {
        (st, t.to_owned(), cmd, renew)
    }

    #[test]
    fn status_line_follows_the_invite_states() {
        let mut d = InviteDialog::default();
        let g = d.open().unwrap();
        assert_eq!(shown(&d), s(Status::Idle, "registering…", false, false));
        d.update(g, InvitePhase::Waiting, Some(cmd()));
        assert_eq!(
            shown(&d),
            s(Status::Waiting, "waiting for worker…", true, true)
        );
        d.paired("build-01".to_owned());
        assert_eq!(
            shown(&d),
            s(Status::Online, "paired · build-01", false, false)
        );

        let (mut d, g) = waiting();
        d.update(g, InvitePhase::Ended(EXPIRED.to_owned()), None);
        assert_eq!(shown(&d), s(Status::Offline, "expired", false, true));

        let (mut d, g) = waiting();
        d.update(g, InvitePhase::Ended("relay.id_changed".to_owned()), None);
        assert_eq!(shown(&d), s(Status::Error, "relay.id_changed", false, true));
    }

    #[test]
    fn closing_keeps_a_waiting_invite_and_plus_shows_it_again() {
        let (mut d, g) = waiting();
        d.close();
        assert!(!d.shown());
        assert_eq!(d.open(), None, "the waiting invite is reused");
        assert!(d.shown());
        assert_eq!(d.command(), Some(&cmd()));
        d.paired("build-01".to_owned());
        let next = d.open();
        assert!(next.is_some_and(|n| n > g), "a paired invite is spent");
    }

    #[test]
    fn new_invite_replaces_a_waiting_one_and_old_reports_are_ignored() {
        let (mut d, g) = waiting();
        let g2 = d.renew().expect("a waiting invite can be replaced");
        assert!(g2 > g);
        assert_eq!(d.command(), None, "the old code is gone");
        d.update(g, InvitePhase::Paired("late".to_owned()), None);
        assert_eq!(
            d.view().status_text,
            "registering…",
            "old reports are ignored"
        );
        assert_eq!(d.renew(), None, "no new invite while registering");
        d.update(g2, InvitePhase::Ended("pair.no_route".to_owned()), None);
        assert!(d.renew().is_some());
    }

    /// `Paired` is terminal for its generation: a later report (the TTL's expire, or the
    /// serving task gone) never replaces it.
    #[test]
    fn a_paired_invite_never_shows_ended() {
        let (mut d, g) = waiting();
        d.paired("build-01".to_owned());
        d.update(
            g,
            InvitePhase::Ended("deck.pairing_endpoint".to_owned()),
            None,
        );
        d.update(g, InvitePhase::Ended(EXPIRED.to_owned()), None);
        assert_eq!(
            shown(&d),
            s(Status::Online, "paired · build-01", false, false)
        );
        assert!(d.open().is_some_and(|n| n > g), "a paired invite is spent");
    }

    #[test]
    fn the_command_never_shows_in_debug() {
        let (d, _) = waiting();
        let text = format!("{d:?} {:?}", d.view());
        assert!(!text.contains("lattice1:"), "{text}");
    }
}
