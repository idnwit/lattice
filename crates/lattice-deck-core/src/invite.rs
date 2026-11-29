//! The deck's one invite and its states (specs/01-pairing.md, Data › Invite states). Sans-IO.

use lattice_key::NodeId;
use lattice_sync_proto::{Contact, Invite, PairSecret};

/// Code an invite ends with once `INVITE_TTL` passed (specs/01-pairing.md, CLI codes).
pub const EXPIRED: &str = "pair.expired";

/// Where an invite is (specs/01-pairing.md, Data › Invite states).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvitePhase {
    /// No contact yet: `registering…`, no code shown.
    Registering,
    /// The code shows; a worker may pair: `waiting for worker…`.
    Waiting,
    /// Terminal: `paired · <worker name>`.
    Paired(String),
    /// Terminal: `expired`, or the error code.
    Ended(String),
}

/// Why a `PairRequest` was refused. Only a log code: the worker sees a close (D53).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PairDeny {
    /// The invite is not `Waiting`, or another request already won its secret.
    #[error("no invite waiting")]
    NotWaiting,
    /// The secret is not the invite's. The invite stays `Waiting`.
    #[error("bad secret")]
    BadSecret,
}

impl PairDeny {
    /// Stable code for logs.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotWaiting => "pair.not_waiting",
            Self::BadSecret => "pair.bad_secret",
        }
    }
}

/// The deck's one invite (specs/01-pairing.md, rules 1–3). Holds the secret: `Debug`
/// redacts it.
#[derive(Debug, Clone)]
pub struct PendingInvite {
    deck: NodeId,
    secret: PairSecret,
    contact: Option<Contact>,
    phase: InvitePhase,
    /// A request won the secret; its save is in progress.
    claimed: bool,
}

impl PendingInvite {
    /// A new invite from `deck` with `secret` from the OS RNG, `Registering` until it has a
    /// contact.
    pub fn new(deck: NodeId, secret: PairSecret) -> Self {
        Self {
            deck,
            secret,
            contact: None,
            phase: InvitePhase::Registering,
            claimed: false,
        }
    }

    /// The deck has a contact: registered at its home relay, or relay `none` (rule 2).
    /// `Registering` becomes `Waiting`.
    pub fn registered(&mut self, contact: Contact) {
        if self.phase == InvitePhase::Registering {
            self.contact = Some(contact);
            self.phase = InvitePhase::Waiting;
        }
    }

    /// A relay id error (`relay.id_changed`, `relay.no_id`) ends a `Registering` invite with
    /// its code (rule 2). A relay timeout is no call here: the invite keeps registering.
    pub fn relay_failed(&mut self, code: &str) {
        if self.phase == InvitePhase::Registering {
            self.phase = InvitePhase::Ended(code.to_owned());
        }
    }

    /// `INVITE_TTL` passed (rule 3): an open invite ends `expired`.
    pub fn expire(&mut self) {
        if matches!(self.phase, InvitePhase::Registering | InvitePhase::Waiting) {
            self.phase = InvitePhase::Ended(EXPIRED.to_owned());
        }
    }

    /// The current phase.
    pub fn phase(&self) -> &InvitePhase {
        &self.phase
    }

    /// True while a new pairing connection may be served (rule 4).
    pub fn waiting(&self) -> bool {
        self.phase == InvitePhase::Waiting && !self.claimed
    }

    /// The invite code, only while `Waiting`. Holds the secret: never log it.
    pub fn code(&self) -> Option<String> {
        if self.phase != InvitePhase::Waiting {
            return None;
        }
        let contact = self.contact.clone()?;
        Some(Invite::new(self.deck, contact, self.secret.clone()).encode())
    }

    /// What `Copy` puts on the clipboard: `echo <code> | lattice add-deck` (UI rule 5), so
    /// the code stays out of `argv`.
    pub fn command(&self) -> Option<String> {
        self.code().map(|c| format!("echo {c} | lattice add-deck"))
    }

    /// Checks a `PairRequest` secret in constant time. The first valid one wins: later
    /// requests get [`PairDeny::NotWaiting`] (rule 4, Invariant 3).
    ///
    /// # Errors
    ///
    /// [`PairDeny`]; a bad secret leaves the invite `Waiting` (rule 10).
    pub fn claim(&mut self, secret: &PairSecret) -> Result<(), PairDeny> {
        if !self.waiting() {
            return Err(PairDeny::NotWaiting);
        }
        if !self.secret.matches(secret) {
            return Err(PairDeny::BadSecret);
        }
        self.claimed = true;
        Ok(())
    }

    /// The claimed request's worker is saved (rule 9).
    pub fn paired(&mut self, worker_name: &str) {
        if self.claimed && self.phase == InvitePhase::Waiting {
            self.phase = InvitePhase::Paired(worker_name.to_owned());
        }
    }

    /// Saving the claimed request's worker failed with `code`: the invite ends with it.
    pub fn save_failed(&mut self, code: &str) {
        if self.claimed && self.phase == InvitePhase::Waiting {
            self.phase = InvitePhase::Ended(code.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::{NodeKey, SecretKeyBytes};

    fn deck() -> NodeId {
        NodeKey::from_secret(SecretKeyBytes::new([1; 32])).node_id()
    }

    fn contact() -> Contact {
        Contact::Direct("192.168.1.9:5000".parse().unwrap())
    }

    fn waiting() -> PendingInvite {
        let mut p = PendingInvite::new(deck(), PairSecret::new([7; 32]));
        p.registered(contact());
        p
    }

    #[test]
    fn the_code_shows_only_while_waiting() {
        let mut p = PendingInvite::new(deck(), PairSecret::new([7; 32]));
        assert_eq!(p.phase(), &InvitePhase::Registering);
        assert_eq!(p.code(), None, "no code while registering");
        p.registered(contact());
        let code = p.code().unwrap();
        let inv = Invite::decode(&code).unwrap();
        assert_eq!((inv.deck(), inv.contact()), (deck(), &contact()));
        assert_eq!(p.command(), Some(format!("echo {code} | lattice add-deck")));
        p.expire();
        assert_eq!(p.phase(), &InvitePhase::Ended(EXPIRED.to_owned()));
        assert_eq!(p.code(), None);
    }

    #[test]
    fn a_relay_id_error_ends_a_registering_invite_only() {
        let mut p = PendingInvite::new(deck(), PairSecret::new([7; 32]));
        p.relay_failed("relay.id_changed");
        assert_eq!(
            p.phase(),
            &InvitePhase::Ended("relay.id_changed".to_owned())
        );
        let mut w = waiting();
        w.relay_failed("relay.no_id");
        assert_eq!(w.phase(), &InvitePhase::Waiting);
    }

    /// specs/01-pairing.md, Invariant 3 (sans-IO half; the concurrent half is in `pair`).
    #[test]
    fn pair_secret_is_single_use() {
        let mut p = waiting();
        let secret = PairSecret::new([7; 32]);
        assert_eq!(p.claim(&PairSecret::new([8; 32])), Err(PairDeny::BadSecret));
        assert!(p.waiting(), "a wrong secret leaves the invite waiting");
        assert_eq!(p.claim(&secret), Ok(()));
        assert_eq!(p.claim(&secret), Err(PairDeny::NotWaiting));
        p.paired("build-01");
        assert_eq!(p.phase(), &InvitePhase::Paired("build-01".to_owned()));
        p.expire();
        assert_eq!(
            p.phase(),
            &InvitePhase::Paired("build-01".to_owned()),
            "terminal"
        );
    }

    #[test]
    fn a_failed_save_ends_the_invite_with_its_code() {
        let mut p = waiting();
        p.claim(&PairSecret::new([7; 32])).unwrap();
        p.save_failed("deck.workers_write");
        assert_eq!(
            p.phase(),
            &InvitePhase::Ended("deck.workers_write".to_owned())
        );
    }

    #[test]
    fn deny_codes_are_stable_and_namespaced() {
        assert_eq!(PairDeny::NotWaiting.code(), "pair.not_waiting");
        assert_eq!(PairDeny::BadSecret.code(), "pair.bad_secret");
    }

    #[test]
    fn the_secret_never_shows_in_debug() {
        let text = format!("{:?}", waiting());
        assert!(text.contains("redacted"), "{text}");
        assert!(!text.contains("lattice1:"), "{text}");
    }
}
