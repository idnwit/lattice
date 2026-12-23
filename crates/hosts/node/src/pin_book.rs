//! The pins added to a running node. A new pin is pending: it lives in memory
//! and in the running connectivity only, and reaches `config.toml` at the
//! first authenticated connection with its peer. A worker's invite is the
//! other way such a pin starts. Its caller owns the book and passes the time
//! in.

use crate::error::LivePinError;
use crate::pending::{PAIR_INVITE_TTL, PendingPins};
use lattice_link_contract::{Chain, NodeId, PairingProof, PairingSecret};
use lattice_pairing::{PairingError, PeerPin, Role, load_config, upsert_and_save_config};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// The running connectivity a [`PinBook`] installs pins into.
pub trait PinInstaller {
    /// Installs or replaces `peer`, its chains, and what every handshake to
    /// it proves with (PAIR-51, PAIR-64).
    ///
    /// # Errors
    ///
    /// The stable live-pin rejection.
    fn install(
        &mut self,
        peer: NodeId,
        chains: Vec<Chain>,
        proof: Option<PairingProof>,
    ) -> Result<(), LivePinError>;

    /// Ends the access of `peer` (PAIR-70).
    fn remove(&mut self, peer: NodeId);

    /// Keeps the pin the invite made for `peer`.
    fn keep(&mut self, peer: NodeId);

    /// Opens the invite of `secret`, or ends the open one (PAIR-63).
    fn invite(&mut self, secret: Option<PairingSecret>);
}

/// What became of one pin added in this run. `kept` says that an older pin of
/// the peer is still in force.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinState {
    /// Waiting for the first connection until `deadline`.
    Pending {
        /// When the attempt is given up.
        deadline: Instant,
    },
    /// Connected and saved.
    Paired,
    /// No connection followed in time.
    Expired {
        /// The peer keeps the pin it had before.
        kept: bool,
    },
    /// Connected, but the pin could not be saved.
    Failed {
        /// Stable error class of the failed write.
        code: &'static str,
        /// The peer keeps the pin it had before.
        kept: bool,
    },
}

/// The latest state of every pin added in this run.
pub type PinStates = BTreeMap<NodeId, PinState>;

/// Why an add did not take effect.
#[derive(Debug, thiserror::Error)]
pub enum AddError {
    /// The configuration cannot be read, or cannot hold the pin.
    #[error(transparent)]
    Config(#[from] PairingError),
    /// The running node refused the pin.
    #[error(transparent)]
    Rejected(#[from] LivePinError),
}

impl AddError {
    /// Stable machine-readable error class.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Config(error) => error.code(),
            Self::Rejected(error) => error.code(),
        }
    }
}

/// A pin that waits for its connection.
#[derive(Debug)]
struct Attempt {
    pin: PeerPin,
    /// The saved pin it would replace, put back when the attempt fails.
    previous: Option<PeerPin>,
}

/// The pins added to one running node.
#[derive(Debug)]
pub struct PinBook<I> {
    data_dir: PathBuf,
    pending: PendingPins,
    attempts: BTreeMap<NodeId, Attempt>,
    installer: I,
    states: watch::Sender<PinStates>,
    invite: Option<Invite>,
    invite_ttl: Duration,
    last_invite: u64,
}

impl<I: PinInstaller> PinBook<I> {
    /// A book over `data_dir` whose pending pins live for `ttl` and whose
    /// invite for `PAIR_INVITE_TTL`.
    pub fn new(data_dir: PathBuf, ttl: Duration, installer: I) -> Self {
        let (states, _) = watch::channel(PinStates::new());
        Self {
            data_dir,
            pending: PendingPins::new(ttl),
            attempts: BTreeMap::new(),
            installer,
            states,
            invite: None,
            invite_ttl: PAIR_INVITE_TTL,
            last_invite: 0,
        }
    }

    /// The same book with another invite time.
    #[must_use]
    pub const fn with_invite_ttl(mut self, ttl: Duration) -> Self {
        self.invite_ttl = ttl;
        self
    }

    /// Installs `pin` as pending, without writing it. Adding the same peer
    /// again replaces the attempt and restarts its time.
    ///
    /// # Errors
    ///
    /// Why the add did not take effect; nothing changed.
    pub fn add(&mut self, now: Instant, pin: PeerPin) -> Result<(), AddError> {
        let peer = pin.peer_id();
        let mut config = load_config(&self.data_dir)?;
        // PAIR-49: a deck can only pair with a worker through its secret.
        if config.role() == Role::Deck && pin.secret().is_none() {
            return Err(PairingError::PairJson.into());
        }
        let proof = pin.secret().map(|secret| PairingProof {
            secret,
            name: name::local_name(&config),
        });
        let previous = config.peers().iter().find(|old| old.peer_id() == peer);
        let previous = previous.cloned();
        // A pin the file cannot hold is refused now, not at the connection.
        config.upsert_peer(pin.clone())?;
        self.installer.install(peer, pin.chains(), proof)?;
        self.attempts.insert(peer, Attempt { pin, previous });
        let deadline = self.pending.start(now, peer);
        self.publish(peer, PinState::Pending { deadline });
        Ok(())
    }

    /// A connection this node opened or accepted: it completes the invite's
    /// holder, and a pin added without a secret.
    pub fn noticed(&mut self, peer: NodeId) {
        if self.holder_is(peer) {
            self.commit_invite(peer);
        } else if self
            .attempts
            .get(&peer)
            .is_some_and(|attempt| attempt.pin.secret().is_none())
        {
            self.connected(peer);
        }
    }

    /// An authenticated connection with `peer` that followed this attempt: a
    /// pending pin is written atomically. When that write fails, the attempt
    /// is taken back.
    pub fn connected(&mut self, peer: NodeId) {
        if self.pending.settle(peer).is_none() {
            return;
        }
        let Some(attempt) = self.attempts.remove(&peer) else {
            return;
        };
        let chains = attempt.pin.chains();
        match self.save(attempt.pin) {
            Ok(()) => {
                tracing::info!(%peer, "pin paired");
                // The secret is spent; the chains stay as they are.
                if let Err(error) = self.installer.install(peer, chains, None) {
                    tracing::warn!(%peer, code = error.code(), "proof not cleared");
                }
                self.publish(peer, PinState::Paired);
            }
            Err(code) => {
                let kept = self.take_back(peer, attempt.previous);
                self.publish(peer, PinState::Failed { code, kept });
            }
        }
    }

    /// Ends the pending attempt of `peer` as if its time passed: an earlier pin
    /// comes back and `Expired` is published. A settled one stays as it is.
    pub fn cancel(&mut self, peer: NodeId) {
        if self.pending.settle(peer).is_none() {
            return;
        }
        let Some(attempt) = self.attempts.remove(&peer) else {
            return;
        };
        let kept = self.take_back(peer, attempt.previous);
        tracing::info!(%peer, kept, "pending pin cancelled");
        self.publish(peer, PinState::Expired { kept });
    }

    /// Writes `pin` into the file as it is now, so a table written since the
    /// attempt began is kept.
    fn save(&self, pin: PeerPin) -> Result<(), &'static str> {
        let peer = pin.peer_id();
        load_config(&self.data_dir)
            .and_then(|mut config| upsert_and_save_config(&self.data_dir, &mut config, pin))
            .map(|_| ())
            .map_err(|error| {
                let code = error.code();
                tracing::warn!(%peer, code, "pin not saved");
                code
            })
    }

    /// Takes back every attempt whose time passed at `now`.
    pub fn expire(&mut self, now: Instant) {
        for peer in self.pending.expire(now) {
            let Some(attempt) = self.attempts.remove(&peer) else {
                continue;
            };
            let kept = self.take_back(peer, attempt.previous);
            tracing::info!(%peer, code = "pair.timeout", kept, "pending pin dropped");
            self.publish(peer, PinState::Expired { kept });
        }
        self.expire_invite(now);
    }

    /// When [`Self::expire`] next has work.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        let invite = self.invite.as_ref().map(|invite| invite.deadline);
        self.pending.next_deadline().into_iter().chain(invite).min()
    }

    /// Every change of a pin's state.
    #[must_use]
    pub fn states(&self) -> watch::Receiver<PinStates> {
        self.states.subscribe()
    }

    /// Puts the running connectivity back; returns whether `peer` stays pinned.
    fn take_back(&mut self, peer: NodeId, previous: Option<PeerPin>) -> bool {
        let Some(previous) = previous else {
            self.installer.remove(peer);
            return false;
        };
        if let Err(error) = self.installer.install(peer, previous.chains(), None) {
            tracing::warn!(%peer, code = error.code(), "old addresses not restored");
        }
        true
    }

    fn publish(&self, peer: NodeId, state: PinState) {
        self.states.send_modify(|states| {
            states.insert(peer, state);
        });
    }
}

#[cfg(test)]
mod tests;

mod invite;
mod name;
use invite::Invite;
pub use invite::{InviteError, InviteOutcome};
