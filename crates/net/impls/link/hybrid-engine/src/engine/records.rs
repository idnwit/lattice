use super::state::*;
use super::wire::*;
use crate::addrs::MAX_ADDR_CHAINS;
use crate::config::PING_INTERVAL;
use bytes::Bytes;
use lattice_link_contract::{Chain, NodeId, dedupe_chains};
use lattice_link_crypto::ControlRecord;
use std::time::Duration;

impl HybridEngine {
    /// The node's own chain candidates carried in addr-exchange: direct
    /// chains for every caller-supplied local interface address, the observed
    /// external endpoint adopted from relay registration (CX-30), and the
    /// relayed chain at the configured relay while registration is live.
    /// Bounded to `MAX_ADDR_CHAINS` and deduplicated by endpoint elements.
    pub(crate) fn own_chains(&self) -> Vec<Chain> {
        let mut chains: Vec<Chain> = self
            .local_addrs
            .iter()
            .copied()
            .map(Chain::direct)
            .collect();
        if let Some(registration) = self.registration.as_ref() {
            if let Some(observed) = registration.observed() {
                chains.push(Chain::direct(observed));
            }
            if registration.is_registered() {
                chains.push(Chain::relayed(registration.relay()));
            }
        }
        let deduped = dedupe_chains(chains);
        deduped[..deduped.len().min(MAX_ADDR_CHAINS)].to_vec()
    }

    /// Marks addr-exchange dirty for every peer with a live session, so the
    /// next cadence tick re-sends the changed own-chains set (CX-24).
    pub(crate) fn dirty_addr_exchange(&mut self) {
        for entry in self.peers.values_mut() {
            if entry.session.is_some() {
                entry.addr_dirty = true;
            }
        }
    }

    /// Seals and sends one encrypted control record on one chain. A chain
    /// without a route is ordinary UDP loss.
    pub(crate) fn send_record_on_chain(
        &mut self,
        peer: NodeId,
        chain: Chain,
        record: &ControlRecord,
    ) {
        let sealed = self.peers.get_mut(&peer).and_then(|entry| {
            let state = entry.session.as_mut()?;
            let index = state.session.session_index();
            let body = state.session.seal(record).ok()?;
            Some((index, body))
        });
        let Some((index, body)) = sealed else {
            return;
        };
        self.send_on_chain(peer, chain, tagged_index(TAG_DATA, index, &body));
    }

    /// Sends one authenticated ping per due chain (CX-6). Chains are pinged
    /// in every state because the ping doubles as NAT keepalive, hole-punch
    /// probe, and the proof that makes a relayed chain usable (CX-28).
    pub(crate) fn drive_pings(&mut self, peer: NodeId, now: Duration) {
        let Some(entry) = self.peers.get(&peer) else {
            return;
        };
        if entry.session.is_none() || !self.pins.contains(&peer) {
            return;
        }
        let due: Vec<Chain> = entry
            .effective_chains()
            .into_iter()
            .filter(|chain| {
                entry
                    .meas
                    .get(chain)
                    .is_some_and(|meas| now >= meas.next_ping)
            })
            .collect();
        for chain in due {
            // The cadence advances whether or not this chain is currently
            // pingable, so an unusable chain never busy-fires its deadline.
            if let Some(entry) = self.peers.get_mut(&peer)
                && let Some(meas) = entry.meas.get_mut(&chain)
            {
                meas.next_ping = now.saturating_add(PING_INTERVAL);
            }
            let route = self
                .peers
                .get(&peer)
                .and_then(|entry| self.route_for_chain(peer, entry, chain));
            if let Some(route) = route {
                self.send_ping(peer, chain, route, now);
            }
        }
    }

    /// Seals and sends one ping on one chain and records it as pending. The
    /// timestamp is the saturating monotonic nanosecond encoding of CX-55.
    pub(crate) fn send_ping(&mut self, peer: NodeId, chain: Chain, route: Route, now: Duration) {
        let sealed = self.peers.get_mut(&peer).and_then(|entry| {
            let meas = entry.meas.get_mut(&chain)?;
            let seq = meas.next_seq;
            meas.next_seq = meas.next_seq.wrapping_add(1);
            let timestamp = u64::try_from(now.as_nanos()).unwrap_or(u64::MAX);
            let body = entry.session.as_mut().and_then(|state| {
                state
                    .session
                    .seal(&ControlRecord::Ping { seq, timestamp })
                    .ok()
            })?;
            let index = entry.session.as_ref()?.session.session_index();
            meas.pending.insert(seq, now);
            Some((index, body))
        });
        let Some((index, body)) = sealed else {
            return;
        };
        self.send_control_route(route, tagged_index(TAG_DATA, index, &body));
    }

    /// Seals and sends one encrypted control record on one route.
    pub(crate) fn send_record(&mut self, peer: NodeId, route: Route, record: &ControlRecord) {
        let sealed = self.peers.get_mut(&peer).and_then(|entry| {
            let state = entry.session.as_mut()?;
            let index = state.session.session_index();
            let body = state.session.seal(record).ok()?;
            Some((index, body))
        });
        let Some((index, body)) = sealed else {
            return;
        };
        self.send_control_route(route, tagged_index(TAG_DATA, index, &body));
    }

    /// Records authenticated control traffic evidence: any valid record on any
    /// chain confirms peer traffic (CX-9) and proves receive-direction chain
    /// liveness on the chain it arrived on (CX-7, CX-19).
    pub(crate) fn record_authenticated(&mut self, peer: NodeId, route: Route) {
        let now = self.now;
        if let Some(entry) = self.peers.get_mut(&peer) {
            entry.last_confirmed = Some(now);
            if let Some(chain) = Self::chain_for_route(entry, route)
                && let Some(meas) = entry.meas.get_mut(&chain)
            {
                meas.last_auth = Some(now);
            }
        }
    }

    /// Handles one authenticated pong: only a pong whose sequence is still
    /// pending on the chain it arrived on confirms a round-trip sample; the
    /// echoed timestamp is opaque and never re-interpreted (CX-20).
    pub(crate) fn handle_pong(&mut self, peer: NodeId, route: Route, seq: u64) {
        let now = self.now;
        let Some(entry) = self.peers.get_mut(&peer) else {
            return;
        };
        let Some(chain) = Self::chain_for_route(entry, route) else {
            return;
        };
        let Some(meas) = entry.meas.get_mut(&chain) else {
            return;
        };
        let Some(sent) = meas.pending.remove(&seq) else {
            return;
        };
        meas.sample(now.saturating_sub(sent));
    }

    pub(crate) fn send_on_chain(&mut self, peer: NodeId, chain: Chain, bytes: Bytes) {
        let route = self
            .peers
            .get(&peer)
            .and_then(|entry| self.route_for_chain(peer, entry, chain));
        if let Some(route) = route {
            self.send_control_route(route, bytes);
        }
    }

    pub(crate) fn send_replayed_init(&mut self, peer: NodeId, route: Route, body: &[u8]) {
        let replay = self
            .peers
            .get(&peer)
            .and_then(|entry| entry.replay_init.clone());
        if let Some((init, resp, confirm)) = replay
            && init.as_ref() == body
        {
            self.send_control_route(route, tagged(TAG_RESP, &resp));
            self.send_control_route(route, confirm);
        }
    }

    /// The runtime chain evidenced by one authenticated INIT arrival route.
    /// A relay route names the relay, never the far side (CX-1).
    pub(crate) fn arrival_chain(route: Route) -> Chain {
        match route {
            Route::Direct(endpoint) => Chain::direct(endpoint),
            Route::Relay(relayed) => Chain::relayed(relayed.relay),
        }
    }

    /// Records authenticated INIT arrival evidence in the runtime-learned
    /// chain set. The set stays deduplicated against external chains and
    /// bounded; when full, the newest evidence displaces the final learned
    /// entry rather than failing admission of the authenticated session.
    /// Nothing is written to pairing configuration.
    pub(crate) fn record_arrival_evidence(entry: &mut PeerEntry, chain: Chain) {
        if entry.effective_chains().contains(&chain) {
            return;
        }
        if entry.learned.len() >= MAX_ADDR_CHAINS {
            entry.learned.pop();
        }
        entry.learned.push(chain);
    }
}
