//! The one-time invite and the pairing proof
//! (`docs/specs/core/07-pairing-invite.md`): what lets an unpinned peer in,
//! and what a node sends to get in.

use super::state::*;
use super::wire::*;
use crate::HybridOutput;
use lattice_link_contract::{NodeId, PairingProof, PairingSecret};
use lattice_link_crypto::Hello;
use std::time::Duration;
use subtle::ConstantTimeEq as _;

/// The proof sent in every handshake to one peer until cleared.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Outbound {
    pub(crate) proof: PairingProof,
    /// Whether the peer answered a handshake that carried it.
    pub(crate) proved: bool,
}

/// The one open invite (PAIR-61, PAIR-62).
#[derive(Debug, Clone, Copy)]
pub(crate) struct OpenInvite {
    pub(crate) secret: PairingSecret,
    /// The first peer that proved the secret (PAIR-66).
    pub(crate) holder: Option<NodeId>,
    /// The holder is pinned by the invite only, until [`super::HybridEngine::pin`].
    pub(crate) provisional: bool,
}

/// Noise reads that `INIT` frames from unknown sources share per window
/// (CX-79).
pub(crate) const MAX_UNKNOWN_READS_PER_WINDOW: usize = 64;

impl PeerEntry {
    /// Whether a proof is set and the peer has not answered it: a session
    /// then stops no handshake, so re-pairing does not wait for it to age.
    pub(crate) fn proof_unanswered(&self) -> bool {
        self.pairing.is_some_and(|outbound| !outbound.proved)
    }
}

impl HybridEngine {
    /// Opens, replaces or ends the invite. A peer the old one still pinned by
    /// itself loses its pin and its state.
    pub(crate) fn set_invite(&mut self, now: Duration, secret: Option<PairingSecret>) {
        self.now = now;
        if let Some(old) = self.invite.take()
            && old.provisional
            && let Some(holder) = old.holder
        {
            self.unpin(now, holder);
            self.remove_peer(now, holder);
        }
        self.invite = secret.map(|secret| OpenInvite {
            secret,
            holder: None,
            provisional: false,
        });
    }

    /// A pin by the caller makes the invite holder's pin permanent.
    pub(crate) fn keep_invite_holder(&mut self, peer: NodeId) {
        if let Some(invite) = self.invite.as_mut()
            && invite.holder == Some(peer)
        {
            invite.provisional = false;
        }
    }

    /// Unpinning the holder consumes the invite.
    pub(crate) fn forget_invite_holder(&mut self, peer: NodeId) {
        if self
            .invite
            .is_some_and(|invite| invite.holder == Some(peer))
        {
            self.invite = None;
        }
    }

    /// Whether `hello` proves the open invite for `peer`, which no other peer
    /// holds (PAIR-65, PAIR-66). The comparison is constant time.
    pub(crate) fn holds_invite(&self, peer: NodeId, hello: &Hello) -> bool {
        let (Some(invite), Some(proof)) = (self.invite, hello.pairing()) else {
            return false;
        };
        let secret_matches = bool::from(invite.secret.as_bytes().ct_eq(proof.secret.as_bytes()));
        secret_matches && invite.holder.is_none_or(|holder| holder == peer)
    }

    /// Gives the invite to `peer` on its first accepted proof, pinning it.
    pub(crate) fn take_invite(&mut self, peer: NodeId, hello: &Hello) {
        let provisional = !self.pins.contains(&peer);
        let (Some(invite), Some(proof)) = (self.invite.as_mut(), hello.pairing()) else {
            return;
        };
        if invite.holder.is_some() {
            return;
        }
        invite.holder = Some(peer);
        invite.provisional = provisional;
        self.pins.insert(peer);
        self.push(HybridOutput::Paired {
            peer,
            name: proof.name,
        });
    }

    /// Sets or clears the proof sent to `peer`. Setting one starts a
    /// handshake at once, over a live session too, so pairing again does not
    /// wait for that session to age.
    pub(crate) fn pair_with(&mut self, now: Duration, peer: NodeId, proof: Option<PairingProof>) {
        self.now = now;
        if validate_identity(peer).is_err() {
            return;
        }
        let Some(proof) = proof else {
            // Clearing nothing changes nothing: no handshake starts for it.
            if let Some(entry) = self.peers.get_mut(&peer)
                && entry.pairing.take().is_some()
            {
                if entry.initiating.as_ref().is_some_and(|init| init.pairing) {
                    entry.initiating = None;
                }
                self.ensure_initiation(peer, now);
            }
            return;
        };
        let created = !self.peers.contains_key(&peer);
        let entry = self
            .peers
            .entry(peer)
            .or_insert_with(|| PeerEntry::lost(now));
        entry.pairing = Some(Outbound {
            proof,
            proved: false,
        });
        entry.initiating = None;
        entry.resp_failures = 0;
        self.ensure_initiation(peer, now);
        if created {
            self.publish_initial(peer);
        }
    }

    /// The peer answered a handshake that carried the proof.
    pub(crate) fn note_proved(&mut self, peer: NodeId) {
        let unanswered = self
            .peers
            .get_mut(&peer)
            .and_then(|entry| entry.pairing.as_mut())
            .filter(|outbound| !outbound.proved);
        if let Some(outbound) = unanswered {
            outbound.proved = true;
            self.push(HybridOutput::Proved { peer });
        }
    }

    /// The window `INIT` frames from unknown sources share: each one costs a
    /// Noise read. Sources of pinned peers never pass through here (CX-79).
    pub(crate) fn allow_unknown_read(&mut self) -> bool {
        let (start, count) = self.unknown_reads;
        if self.now >= start.saturating_add(INIT_WINDOW) {
            self.unknown_reads = (self.now, 1);
            return true;
        }
        if count >= MAX_UNKNOWN_READS_PER_WINDOW {
            return false;
        }
        self.unknown_reads = (start, count.saturating_add(1));
        true
    }
}
