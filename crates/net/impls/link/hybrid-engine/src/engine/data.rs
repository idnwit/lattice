use super::state::*;
use super::wire::*;
use crate::HybridOutput;
use crate::addrs::{MAX_ADDR_CHAINS, decode_chains};
use crate::measure::{ChainMeas, DirectState};
use lattice_link_contract::{Chain, NodeId, dedupe_chains};
use lattice_link_crypto::ControlRecord;
use lattice_relay_proto::{DiscoveryResult, RELAY_CONNECT_RETRY, RelayClientOutput};
use std::net::SocketAddr;
use std::time::Duration;

impl HybridEngine {
    /// Every peer whose session could plausibly own an inbound record, best
    /// evidence first: the relay routing hint (conn_id attribution of the
    /// client's own discovery), then the exact `(index, route)` bootstrap
    /// key, then the cross-route scan of the per-peer-unique index (CX-53).
    /// Because indexes are unique only per peer, two peers may collide on
    /// one index while the receive route matches installed chains of both —
    /// a deterministic first-match scan would then misdeliver. Trying every
    /// plausible session in AEAD-open order is safe: a failed open marks
    /// nothing in the replay window, and only the true owner's keys can ever
    /// open the frame.
    pub(crate) fn candidates_for_index(
        &self,
        index: u32,
        route: Route,
        hint: Option<NodeId>,
    ) -> Vec<NodeId> {
        let mut out: Vec<NodeId> = Vec::new();
        let push = |out: &mut Vec<NodeId>, peer: NodeId| {
            if !out.contains(&peer) {
                out.push(peer);
            }
        };
        if let Some(peer) = hint
            && self
                .peers
                .get(&peer)
                .and_then(|entry| entry.session.as_ref())
                .is_some_and(|state| state.session.session_index() == index)
        {
            push(&mut out, peer);
        }
        if let Some(set) = self.session_indices.get(&(index, route)) {
            for peer in set {
                push(&mut out, *peer);
            }
        }
        for ((known, _), set) in &self.session_indices {
            if *known != index {
                continue;
            }
            for peer in set {
                if self.pins.contains(peer)
                    && self
                        .peers
                        .get(peer)
                        .is_some_and(|entry| self.chain_for_route(entry, route).is_some())
                {
                    push(&mut out, *peer);
                }
            }
        }
        out
    }

    pub(crate) fn handle_data(&mut self, route: Route, body: &[u8], routing_peer: Option<NodeId>) {
        let Some((index_bytes, frame)) = body.split_first_chunk::<4>() else {
            return;
        };
        let index = u32::from_be_bytes(*index_bytes);
        let candidates = self.candidates_for_index(index, route, routing_peer);
        if candidates.is_empty() {
            self.unknown_index(route, index);
            return;
        }
        for peer in candidates {
            if self.try_open_data(peer, index, route, frame) {
                return;
            }
        }
        // The index is known but no plausible session opened the frame: a
        // forgery or replay addressed at a live index, silently dropped
        // without an unknown-index echo (CX-37).
    }

    /// Tries one candidate peer's session on an inbound indexed frame.
    /// Returns false without any state mutation when the peer is implausible
    /// or the frame does not open; on success the record is fully processed.
    pub(crate) fn try_open_data(
        &mut self,
        peer: NodeId,
        index: u32,
        route: Route,
        frame: &[u8],
    ) -> bool {
        if !self.pins.contains(&peer) || !self.route_matches(peer, route) {
            return false;
        }
        let opened = {
            let Some(entry) = self.peers.get_mut(&peer) else {
                return false;
            };
            let Some(state) = entry.session.as_mut() else {
                return false;
            };
            if state.session.session_index() != index {
                return false;
            }
            let Ok(record) = state.session.open(frame) else {
                return false;
            };
            let newly_confirmed = matches!(record, ControlRecord::Confirm) && !state.peer_confirmed;
            if newly_confirmed {
                state.peer_confirmed = true;
            }
            (record, newly_confirmed)
        };
        let (record, newly_confirmed) = opened;
        // Authentication and the replay window have passed: only now may the
        // record affect state (CX-19). Any record confirms peer traffic (CX-9)
        // and receive-direction liveness on its chain.
        self.record_authenticated(peer, route);
        match record {
            ControlRecord::Confirm => {}
            ControlRecord::Ping { seq, timestamp } => {
                // Pongs answer on the same chain their ping arrived on and echo
                // the sequence and timestamp exactly (CX-7, CX-20).
                self.send_record(peer, route, &ControlRecord::Pong { seq, timestamp });
            }
            ControlRecord::Pong { seq, .. } => self.handle_pong(peer, route, seq),
            ControlRecord::AddrExchange(bytes) => self.apply_addr_exchange(peer, &bytes),
            // META is opaque extension metadata; it is still authenticated
            // traffic.
            ControlRecord::Meta(_) => {}
        }
        if newly_confirmed {
            // UDP may reorder the responder's first CONFIRM before its RESP. One
            // authenticated echo on the false-to-true transition repairs that loss
            // ordering without unbounded CONFIRM ping-pong: an already-confirmed
            // side never answers another CONFIRM.
            self.send_confirm(peer, route);
        }
        self.refresh(peer);
        true
    }

    /// Applies one authenticated addr-exchange record (CX-19, CX-24, CX-47).
    ///
    /// The learned set replaces wholesale with each record because the sender
    /// advertises its full chain set; it is layered over the external set and
    /// never feeds `add_chains`. Exception: endpoints with fresh authenticated
    /// traffic or carrying the live session survive replacement, because a
    /// transiently-empty advertisement must not amputate proven connectivity.
    /// Only a genuinely new direct endpoint enters `punching` — an endpoint
    /// already present in the effective set is unchanged, so no re-punch
    /// restarts (CX-24). Measurement entries for chains no longer effective
    /// are pruned; entries for surviving chains keep their evidence.
    ///
    /// Cross-peer attribution: learned endpoints authenticate inbound session
    /// traffic only through the per-peer session-index table. A record is
    /// attributed to a peer only when its index matches that peer's session
    /// *and* the receive route matches that same peer's effective chains, and
    /// it must then still open under that session's AEAD keys. A malicious
    /// peer echoing another peer's endpoint therefore cannot attract or
    /// re-attribute that peer's traffic — at worst its own punch pings go to
    /// an endpoint that cannot answer them, which is ordinary UDP loss.
    /// Extends a freshly advertised learned set with previously learned
    /// direct endpoints that proven evidence says still work: fresh
    /// authenticated traffic or the live session route. Relayed
    /// session-arrival evidence is handled separately because conn_ids are
    /// route hints rather than peer endpoints.
    pub(crate) fn retain_proven_learned(
        entry: &PeerEntry,
        learned: &mut Vec<Chain>,
        now: Duration,
    ) {
        for chain in entry.learned.iter().copied() {
            if chain.is_relayed() || learned.len() >= MAX_ADDR_CHAINS {
                continue;
            }
            let proven = entry
                .meas
                .get(&chain)
                .is_some_and(|meas| meas.direct_state(now) == DirectState::Up);
            let carries_session = entry
                .session
                .as_ref()
                .is_some_and(|state| state.route == Route::Direct(chain.endpoint()));
            if (proven || carries_session) && !learned.contains(&chain) {
                learned.push(chain);
            }
        }
    }

    /// Guarantees that the chain carrying the live session survives an
    /// addr-exchange replacement, even when the fresh advertisement already
    /// fills the learned-chain bound. This is what keeps authenticated INIT
    /// arrival evidence effective for the session it bootstrapped; external
    /// chains need no duplicate runtime entry.
    pub(crate) fn retain_session_arrival(
        entry: &PeerEntry,
        learned: &mut Vec<Chain>,
        relay: SocketAddr,
    ) {
        let Some(state) = entry.session.as_ref() else {
            return;
        };
        let chain = Self::arrival_chain(state.route, relay);
        if entry.chains.contains(&chain) || learned.contains(&chain) {
            return;
        }
        if learned.len() >= MAX_ADDR_CHAINS {
            learned.pop();
        }
        learned.push(chain);
    }

    pub(crate) fn apply_addr_exchange(&mut self, peer: NodeId, bytes: &[u8]) {
        let Some(decoded) = decode_chains(bytes) else {
            return;
        };
        let now = self.now;
        let relay = self.relay_client.relay();
        let learned = dedupe_chains(decoded);
        let learned = learned[..learned.len().min(MAX_ADDR_CHAINS)].to_vec();
        let Some(entry) = self.peers.get_mut(&peer) else {
            return;
        };
        let before: std::collections::BTreeSet<SocketAddr> = entry
            .effective_chains()
            .iter()
            .filter(|chain| !chain.is_relayed())
            .map(|chain| chain.endpoint())
            .collect();
        // A record replaces the learned set wholesale because the sender
        // advertises its full chains — with one safety exception: a direct
        // endpoint with fresh authenticated traffic or a chain carrying the
        // live session is proven-working connectivity, and a later
        // advertisement that no longer contains it (for example because the
        // sender's relay registration — its only source of external
        // candidates — is currently down) must not amputate the working path.
        // Proven direct chains are retained behind the fresh entries until
        // their own evidence dies out; the live session's arrival chain is
        // always retained, displacing one fresh entry if the bound is full.
        let mut learned = learned;
        Self::retain_proven_learned(entry, &mut learned, now);
        Self::retain_session_arrival(entry, &mut learned, relay);
        entry.learned = learned;
        let effective = entry.effective_chains();
        // Prune measurement of chains that left the effective set.
        entry.meas.retain(|chain, _| effective.contains(chain));
        for chain in effective {
            if entry.meas.contains_key(&chain) {
                continue;
            }
            let new_direct = !chain.is_relayed() && !before.contains(&chain.endpoint());
            entry.meas.insert(
                chain,
                ChainMeas {
                    next_ping: now,
                    punching_since: new_direct.then_some(now),
                    ..ChainMeas::default()
                },
            );
        }
    }

    pub(crate) fn unknown_index(&mut self, route: Route, index: u32) {
        if self
            .session_indices
            .keys()
            .any(|(known, _)| *known == index)
        {
            return;
        }
        let now = self.now;
        // Stale echo sources are evicted before admission: a one-off source
        // must not occupy one of the bounded route slots forever.
        self.unknown_index_counts
            .retain(|_, (_, last)| now.saturating_sub(*last) < UNKNOWN_INDEX_TTL);
        if !self.unknown_index_counts.contains_key(&route)
            && self.unknown_index_counts.len() >= MAX_UNKNOWN_ROUTES
        {
            return;
        }
        let (count, last) = self.unknown_index_counts.entry(route).or_insert((0, now));
        *count = (*count).wrapping_add(1);
        *last = now;
        if *count % UNKNOWN_INDEX_EVERY != 1 {
            return;
        }
        self.send_control_route(route, tagged_index(TAG_UNKNOWN_INDEX, index, &[]), now);
    }

    pub(crate) fn push_relay_outputs(&mut self, outputs: Vec<RelayClientOutput<NodeId>>) {
        for output in outputs {
            match output {
                RelayClientOutput::Transmit(action) => {
                    self.push(HybridOutput::Transmit(transmit_of(action)));
                }
                RelayClientOutput::Datagram {
                    source_conn_id,
                    routing_peer,
                    payload,
                } => {
                    self.handle_connectivity(Route::Relay(source_conn_id), payload, routing_peer);
                }
                RelayClientOutput::Registered { .. } => {
                    // The observed external endpoint joins the own-chains set
                    // (CX-30): addr-exchange is dirty for every live session.
                    self.dirty_addr_exchange();
                }
                RelayClientOutput::RegistrationRejected { .. } => {
                    // A rejection returns the relay client to `Disconnected`,
                    // whose own deadline table is intentionally empty. CX-62
                    // ownership therefore schedules one fresh connect on the
                    // same bounded connect-retry cadence instead of leaving
                    // the node undiscoverable.
                    self.relay_retry_at = Some(self.now.saturating_add(RELAY_CONNECT_RETRY));
                }
                RelayClientOutput::Discovery {
                    target,
                    result: DiscoveryResult::Found { .. },
                } => {
                    let now = self.now;
                    let waiting = self.peers.get(&target).is_some_and(|entry| {
                        entry
                            .initiating
                            .as_ref()
                            .is_some_and(|init| init.chain.is_relayed())
                    });
                    if waiting {
                        // Discovered conn_ids are relay-routing evidence used at
                        // transmission time; they are never proof of control authenticity.
                        if let Some(entry) = self.peers.get_mut(&target)
                            && let Some(init) = entry.initiating.as_mut()
                        {
                            init.next_retry = now;
                        }
                        self.drive_initiation(target, now);
                    }
                    // A resolved conn_id makes the relay chain usable (CX-28),
                    // so selection and state are re-evaluated even when no
                    // initiation was waiting on it.
                    self.refresh(target);
                }
                _ => {}
            }
        }
    }

    pub(crate) fn push(&mut self, output: HybridOutput) {
        if self.outputs.len() < MAX_OUTPUTS {
            self.outputs.push_back(output);
        }
    }
}
