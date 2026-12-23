//! The worker's one-time invite (`docs/specs/core/07-pairing-invite.md`): one
//! secret in memory, the deck that holds it, and how it ends.

use super::{Attempt, PinBook, PinInstaller, PinState};
use lattice_link_contract::{NodeId, PAIRING_SECRET_BYTES, PairingSecret, PeerName};
use lattice_pairing::{
    PairingError, PeerPin, Role, load_config, load_or_create_identity, render_invite_payload,
};
use std::sync::mpsc::SyncSender;
use std::time::Instant;

/// How an invite ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InviteOutcome {
    /// A deck connected and was saved.
    Paired {
        /// The deck.
        peer: NodeId,
        /// The name it sent, possibly empty.
        name: String,
    },
    /// Its time passed without a pairing.
    Timeout,
    /// A newer invite took its place (PAIR-62).
    Replaced,
    /// The deck connected but could not be saved (PAIR-70).
    Failed {
        /// Stable error class of the failed write.
        code: &'static str,
    },
}

/// Why no invite was opened.
#[derive(Debug, thiserror::Error)]
pub enum InviteError {
    /// Only a worker invites (PAIR-74).
    #[error("this node is not a worker")]
    NotWorker,
    /// The configuration or identity cannot be read.
    #[error(transparent)]
    Config(#[from] PairingError),
    /// No randomness for the secret.
    #[error("no random source for the invite secret")]
    Entropy,
    /// The node has shut down.
    #[error("the node has shut down")]
    Closed,
}

impl InviteError {
    /// Stable machine-readable error class.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NotWorker => "node.not_running",
            Self::Config(error) => error.code(),
            Self::Entropy => "node.io",
            Self::Closed => "node.closed",
        }
    }
}

/// The open invite.
#[derive(Debug)]
pub(super) struct Invite {
    pub(super) id: u64,
    pub(super) deadline: Instant,
    reply: SyncSender<InviteOutcome>,
    /// The deck that proved the secret, waiting for its connection.
    holder: Option<Attempt>,
}

impl<I: PinInstaller> PinBook<I> {
    /// Opens the invite of a worker, replacing an open one. Returns its id and
    /// the payload to show; `reply` receives how it ends.
    ///
    /// # Errors
    ///
    /// Why no invite was opened; an open one then stays.
    pub fn open_invite(
        &mut self,
        now: Instant,
        reply: SyncSender<InviteOutcome>,
    ) -> Result<(u64, String), InviteError> {
        let config = load_config(&self.data_dir)?;
        if config.role() != Role::Worker {
            return Err(InviteError::NotWorker);
        }
        let key = load_or_create_identity(&self.data_dir)?;
        let mut bytes = [0; PAIRING_SECRET_BYTES];
        getrandom::fill(&mut bytes).map_err(|_| InviteError::Entropy)?;
        let secret = PairingSecret::from_bytes(bytes);
        self.end_invite(InviteOutcome::Replaced);
        self.installer.invite(Some(secret));
        self.last_invite = self.last_invite.wrapping_add(1);
        self.invite = Some(Invite {
            id: self.last_invite,
            deadline: now + self.invite_ttl,
            reply,
            holder: None,
        });
        let payload = render_invite_payload(&config, &key, &secret);
        Ok((self.last_invite, payload))
    }

    /// The command that opened invite `id` ended (PAIR-63).
    pub fn close_invite(&mut self, id: u64) {
        if self.invite.as_ref().is_some_and(|invite| invite.id == id) {
            // Nobody reads this outcome: the command is gone.
            self.end_invite(InviteOutcome::Timeout);
        }
    }

    /// The connectivity accepted `peer` as the holder of the invite, under
    /// `name` (PAIR-66, PAIR-79).
    pub fn accepted(&mut self, peer: NodeId, name: PeerName) {
        let Some(deadline) = self
            .invite
            .as_ref()
            .filter(|invite| invite.holder.is_none())
            .map(|invite| invite.deadline)
        else {
            return;
        };
        let name = (!name.as_str().is_empty()).then(|| name.as_str().to_owned());
        let previous = load_config(&self.data_dir).ok().and_then(|config| {
            let pinned = config.peers().iter().find(|pin| pin.peer_id() == peer);
            pinned.cloned()
        });
        // PAIR-72: the new name, and no addresses: a worker never dials.
        let Ok(pin) = PeerPin::new(peer, name, Vec::new()) else {
            // The connectivity checked both; end rather than half-pair.
            self.installer.remove(peer);
            self.end_invite(InviteOutcome::Failed {
                code: "pair.peer_id",
            });
            return;
        };
        if let Some(invite) = self.invite.as_mut() {
            invite.holder = Some(Attempt { pin, previous });
        }
        self.publish(peer, PinState::Pending { deadline });
    }

    /// Whether `peer` holds the invite.
    pub(super) fn holder_is(&self, peer: NodeId) -> bool {
        self.invite
            .as_ref()
            .and_then(|invite| invite.holder.as_ref())
            .is_some_and(|attempt| attempt.pin.peer_id() == peer)
    }

    /// The holder connected: save it and end the invite (PAIR-67).
    pub(super) fn commit_invite(&mut self, peer: NodeId) {
        let Some(mut invite) = self.invite.take() else {
            return;
        };
        let Some(attempt) = invite.holder.take() else {
            return;
        };
        let name = attempt.pin.name().unwrap_or_default().to_owned();
        let outcome = match self.save(attempt.pin) {
            Ok(()) => {
                tracing::info!(%peer, "deck paired");
                self.installer.keep(peer);
                self.publish(peer, PinState::Paired);
                InviteOutcome::Paired { peer, name }
            }
            Err(code) => {
                let kept = self.take_back(peer, attempt.previous);
                self.publish(peer, PinState::Failed { code, kept });
                InviteOutcome::Failed { code }
            }
        };
        self.installer.invite(None);
        // Err: the command that waited is gone.
        invite.reply.try_send(outcome).ok();
    }

    /// Ends the open invite when its time passed at `now`.
    pub(super) fn expire_invite(&mut self, now: Instant) {
        if self
            .invite
            .as_ref()
            .is_some_and(|invite| invite.deadline <= now)
        {
            tracing::info!(code = "pair.timeout", "invite ended");
            self.end_invite(InviteOutcome::Timeout);
        }
    }

    /// Ends the open invite without a pairing.
    fn end_invite(&mut self, outcome: InviteOutcome) {
        let Some(invite) = self.invite.take() else {
            return;
        };
        if let Some(attempt) = invite.holder {
            let peer = attempt.pin.peer_id();
            let kept = self.take_back(peer, attempt.previous);
            self.publish(peer, PinState::Expired { kept });
        }
        self.installer.invite(None);
        // Err: the command that waited is gone.
        invite.reply.try_send(outcome).ok();
    }
}
