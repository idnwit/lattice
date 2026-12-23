//! Live-pin command submission and owner-side application.
//!
//! The command path is deliberately small: bounded synchronous handoff to the
//! single transport owner, then chain replacement before first-time control
//! admission. No lock, unbounded queue, or second configuration store exists.

use crate::error::LivePinError;
use lattice_identity::x25519_public;
use lattice_link_contract::{Chain, LinkInput, NodeId, PairingProof, PairingSecret, PeerLink};
use lattice_link_udp::UdpWake;
use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::time::Duration;
use tokio::sync::watch;

/// Bounded live-pin commands waiting for the single owner to apply them.
///
/// Deck pairing is user-rate, so eight commands absorb a burst without
/// creating a second unbounded configuration store. Excess submissions are
/// rejected rather than queued or coalesced because each carries a distinct
/// replacement chain set.
pub const LIVE_PIN_COMMAND_CAPACITY: usize = 8;

pub(crate) enum LivePinCommand {
    Install {
        peer: NodeId,
        chains: Vec<Chain>,
        proof: Option<PairingProof>,
    },
    Remove {
        peer: NodeId,
    },
    /// Keeps the pin an accepted invite made (PAIR-67).
    Keep {
        peer: NodeId,
    },
    /// Opens or ends the invite of the link.
    Invite(Option<PairingSecret>),
}

/// Owner half of the bounded live-pin command channel.
pub(crate) type LivePinReceiver = Receiver<LivePinCommand>;

/// Creates the bounded live-pin command channel for one transport owner.
pub(crate) fn live_pin_channel(
    wake: UdpWake,
    local: NodeId,
) -> (LivePinSubmitter, LivePinReceiver) {
    let (tx, rx) = sync_channel(LIVE_PIN_COMMAND_CAPACITY);
    (LivePinSubmitter::new(tx, wake, local), rx)
}

/// Bounded submission half of the live-pin command channel.
#[derive(Clone)]
pub(crate) struct LivePinSubmitter {
    local: NodeId,
    tx: SyncSender<LivePinCommand>,
    wake: UdpWake,
}

impl LivePinSubmitter {
    pub(crate) const fn new(tx: SyncSender<LivePinCommand>, wake: UdpWake, local: NodeId) -> Self {
        Self { local, tx, wake }
    }

    pub(crate) fn submit(
        &self,
        peer: NodeId,
        chains: Vec<Chain>,
        proof: Option<PairingProof>,
    ) -> Result<(), LivePinError> {
        // Pairing owns payload, role, self-pairing, and persisted-shape
        // validation. The self and CX-44 checks here are defensive boundary
        // validation, so neither can enter the owner thread.
        if peer == self.local {
            return Err(LivePinError::SelfPeer);
        }
        if x25519_public(&peer).is_err() {
            return Err(LivePinError::InvalidPeer);
        }
        let command = LivePinCommand::Install {
            peer,
            chains,
            proof,
        };
        match self.tx.try_send(command) {
            Ok(()) => {
                self.wake.wake();
                Ok(())
            }
            Err(TrySendError::Full(_command)) => Err(LivePinError::Full),
            Err(TrySendError::Disconnected(_command)) => Err(LivePinError::Closed),
        }
    }

    /// Ends one peer's access. Waits for room, because a removal must not be
    /// shed (PAIR-67); the owner drains the queue on every turn.
    pub(crate) fn remove(&self, peer: NodeId) {
        self.send(LivePinCommand::Remove { peer });
    }

    /// Makes an invite's pin permanent. Waits for room, like a removal.
    pub(crate) fn keep(&self, peer: NodeId) {
        self.send(LivePinCommand::Keep { peer });
    }

    /// Opens or ends the invite. Waits for room, like a removal.
    pub(crate) fn invite(&self, secret: Option<PairingSecret>) {
        self.send(LivePinCommand::Invite(secret));
    }

    fn send(&self, command: LivePinCommand) {
        // Err: the owner stopped, and with it every access.
        if self.tx.send(command).is_ok() {
            self.wake.wake();
        }
    }
}

/// Applies one queued live pin entirely inside the owner thread.
fn apply_live_pin(
    link: &mut impl PeerLink,
    now: Duration,
    peer: NodeId,
    (chains, proof): (&[Chain], Option<PairingProof>),
    already_applied: bool,
) -> bool {
    // Chains change before admission. For a new peer, the unpinned
    // `add_chains` cannot initiate or admit control; `pin` then admits and
    // initiates only with the replacement set. For an existing peer,
    // `add_chains` is already the complete replacement trigger, so a
    // redundant `pin` must not initiate once on the stale set first.
    // The proof goes first, so the first handshake already carries it.
    link.handle(now, LinkInput::PairWith { peer, proof });
    if link.add_chains(now, peer, chains).is_err() {
        return false;
    }
    already_applied || link.pin(now, peer).is_ok()
}

/// Drains the bounded synchronous pin queue before QUIC work. The queue cap
/// bounds the work; failed commands are dropped rather than retried because
/// replacement pairing input must persist and submit again. An unpinned peer's
/// connections close in the same turn (RL-7).
pub(crate) fn drain_live_pins(
    link: &mut impl PeerLink,
    peers: &mut BTreeSet<NodeId>,
    commands: &Receiver<LivePinCommand>,
    now: Duration,
    pins: &watch::Sender<BTreeSet<NodeId>>,
) -> bool {
    while let Ok(command) = commands.try_recv() {
        let changed = match command {
            LivePinCommand::Install {
                peer,
                chains,
                proof,
            } => {
                let already_applied = peers.contains(&peer);
                apply_live_pin(link, now, peer, (&chains, proof), already_applied)
                    && peers.insert(peer)
            }
            LivePinCommand::Keep { peer } => link.pin(now, peer).is_ok() && peers.insert(peer),
            LivePinCommand::Invite(secret) => {
                link.handle(now, LinkInput::Invite(secret));
                false
            }
            LivePinCommand::Remove { peer } => {
                link.unpin(now, peer);
                link.remove_peer(now, peer);
                peers.remove(&peer)
            }
        };
        if changed && pins.send(peers.clone()).is_err() {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_identity::NodeKey;
    use lattice_link_udp::UdpIo;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
    }

    #[test]
    fn a_full_live_pin_queue_rejects_without_dropping_queued_commands() {
        let io = UdpIo::bind(addr(0)).expect("test udp socket");
        let (tx, rx) = std::sync::mpsc::sync_channel(LIVE_PIN_COMMAND_CAPACITY);
        let local = NodeKey::from_seed([40; 32]).node_id();
        let submitter = LivePinSubmitter::new(tx, io.waker(), local);
        let peer = NodeKey::from_seed([41; 32]).node_id();
        for index in 0..LIVE_PIN_COMMAND_CAPACITY {
            submitter
                .submit(peer, vec![Chain::direct(addr(40_000 + index as u16))], None)
                .expect("capacity command accepted");
        }
        assert_eq!(
            submitter.submit(peer, vec![Chain::direct(addr(40_100))], None),
            Err(LivePinError::Full),
            "case=full"
        );
        let mut drained = 0_usize;
        while rx.try_recv().is_ok() {
            drained = drained.saturating_add(1);
        }
        assert_eq!(
            drained, LIVE_PIN_COMMAND_CAPACITY,
            "case=queued_commands_kept"
        );
    }
}
