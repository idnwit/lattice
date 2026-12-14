//! Live-pin command submission and owner-side application.
//!
//! The command path is deliberately small: bounded synchronous handoff to the
//! single transport owner, then chain replacement before first-time control
//! admission. No lock, unbounded queue, or second configuration store exists.

use crate::error::LivePinError;
use lattice_identity::x25519_public;
use lattice_link_contract::{Chain, NodeId, PeerLink};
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

pub(crate) struct LivePinCommand {
    peer: NodeId,
    chains: Vec<Chain>,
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

/// Nonblocking bounded submission half of the live-pin command channel.
pub(crate) struct LivePinSubmitter {
    local: NodeId,
    tx: SyncSender<LivePinCommand>,
    wake: UdpWake,
}

impl LivePinSubmitter {
    pub(crate) const fn new(tx: SyncSender<LivePinCommand>, wake: UdpWake, local: NodeId) -> Self {
        Self { local, tx, wake }
    }

    pub(crate) fn submit(&self, peer: NodeId, chains: Vec<Chain>) -> Result<(), LivePinError> {
        // Pairing owns payload, role, self-pairing, and persisted-shape
        // validation. The self and CX-44 checks here are defensive boundary
        // validation, so neither can enter the owner thread.
        if peer == self.local {
            return Err(LivePinError::SelfPeer);
        }
        if x25519_public(&peer).is_err() {
            return Err(LivePinError::InvalidPeer);
        }
        let command = LivePinCommand { peer, chains };
        match self.tx.try_send(command) {
            Ok(()) => {
                self.wake.wake();
                Ok(())
            }
            Err(TrySendError::Full(_command)) => Err(LivePinError::Full),
            Err(TrySendError::Disconnected(_command)) => Err(LivePinError::Closed),
        }
    }
}

/// Applies one queued live pin entirely inside the owner thread.
fn apply_live_pin(
    link: &mut impl PeerLink,
    now: Duration,
    command: LivePinCommand,
    already_applied: bool,
) -> bool {
    // Chains change before admission. For a new peer, the unpinned
    // `add_chains` cannot initiate or admit control; `pin` then admits and
    // initiates only with the replacement set. For an existing peer,
    // `add_chains` is already the complete replacement trigger, so a
    // redundant `pin` must not initiate once on the stale set first.
    if link.add_chains(now, command.peer, &command.chains).is_err() {
        return false;
    }
    already_applied || link.pin(now, command.peer).is_ok()
}

/// Drains the bounded synchronous pin queue before QUIC work. The queue cap
/// bounds the work; failed commands are dropped rather than retried because
/// replacement pairing input must persist and submit again.
pub(crate) fn drain_live_pins(
    link: &mut impl PeerLink,
    peers: &mut BTreeSet<NodeId>,
    commands: &Receiver<LivePinCommand>,
    now: Duration,
    pins: &watch::Sender<BTreeSet<NodeId>>,
) -> bool {
    while let Ok(command) = commands.try_recv() {
        let peer = command.peer;
        let already_applied = peers.contains(&peer);
        if apply_live_pin(link, now, command, already_applied)
            && peers.insert(peer)
            && pins.send(peers.clone()).is_err()
        {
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
                .submit(peer, vec![Chain::direct(addr(40_000 + index as u16))])
                .expect("capacity command accepted");
        }
        assert_eq!(
            submitter.submit(peer, vec![Chain::direct(addr(40_100))]),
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
