use super::state::*;
use super::wire::*;
use crate::HybridOutput;
use crate::addrs::MAX_ADDR_CHAINS;
use crate::config::PING_INTERVAL;
use bytes::Bytes;
use lattice_link_contract::Transmit;
use lattice_link_contract::{Chain, NodeId, dedupe_chains};
use lattice_link_crypto::ControlRecord;
use std::net::SocketAddr;
use std::time::Duration;

impl HybridEngine {
    /// The node's own chain candidates carried in addr-exchange: direct
    /// chains for every caller-supplied local interface address, the observed
    /// external endpoint adopted from relay registration (CX-30), and the
    /// relayed chain at the one configured relay while registration is live.
    /// Bounded to `MAX_ADDR_CHAINS` and deduplicated by endpoint elements.
    pub(crate) fn own_chains(&self) -> Vec<Chain> {
        let mut chains: Vec<Chain> = self
            .local_addrs
            .iter()
            .copied()
            .map(Chain::direct)
            .collect();
        if let Some(observed) = self.relay_client.observed_endpoint() {
            chains.push(Chain::direct(observed));
        }
        if self.relay_client.is_registered() {
            chains.push(Chain::relayed(self.relay_client.relay()));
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

    /// Seals and sends one encrypted control record on one chain, resolving
    /// relayed chains through the session or discovered conn_id exactly like
    /// payload sends. An unresolvable relay route is ordinary UDP loss.
    pub(crate) fn send_record_on_chain(
        &mut self,
        peer: NodeId,
        chain: Chain,
        record: &ControlRecord,
        now: Duration,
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
        self.send_on_chain(peer, chain, tagged_index(TAG_DATA, index, &body), now);
    }

    /// Sends one authenticated ping per due chain (CX-6). Direct chains are
    /// pinged in every state because the ping doubles as NAT keepalive and
    /// hole-punch probe; relay chains are pinged only when usable (CX-28),
    /// and a missing conn_id triggers rediscovery at the same cadence instead.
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
            if chain.is_relayed() {
                self.drive_relay_ping(peer, chain, now);
            } else {
                self.send_ping(peer, chain, Route::Direct(chain.endpoint()), now);
            }
        }
    }

    /// Relay-chain ping step: ping through the discovered conn_id when the
    /// chain is usable (CX-28), or run discovery at the ping cadence instead.
    /// Chains at foreign relay endpoints are never usable in this phase.
    pub(crate) fn drive_relay_ping(&mut self, peer: NodeId, chain: Chain, now: Duration) {
        if chain.endpoint() != self.relay_client.relay() {
            return;
        }
        self.start(now);
        if !self.relay_client.is_registered() {
            return;
        }
        if let Some(conn_id) = self.relay_client.discovered_conn_id(&peer) {
            self.send_ping(peer, chain, Route::Relay(conn_id), now);
        } else {
            let outputs = self.relay_client.discover(peer);
            self.push_relay_outputs(outputs);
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
        self.send_control_route(route, tagged_index(TAG_DATA, index, &body), now);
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
        let now = self.now;
        self.send_control_route(route, tagged_index(TAG_DATA, index, &body), now);
    }

    /// Records authenticated control traffic evidence: any valid record on any
    /// chain confirms peer traffic (CX-9) and proves receive-direction chain
    /// liveness on the chain it arrived on (CX-7, CX-19).
    pub(crate) fn record_authenticated(&mut self, peer: NodeId, route: Route) {
        let now = self.now;
        let relay = self.relay_client.relay();
        if let Some(entry) = self.peers.get_mut(&peer) {
            entry.last_confirmed = Some(now);
            if let Some(chain) = Self::route_chain(entry, route, relay)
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
        let relay = self.relay_client.relay();
        let Some(entry) = self.peers.get_mut(&peer) else {
            return;
        };
        let Some(chain) = Self::route_chain(entry, route, relay) else {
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

    pub(crate) fn send_on_chain(
        &mut self,
        peer: NodeId,
        chain: Chain,
        bytes: Bytes,
        now: Duration,
    ) {
        if chain.is_relayed() {
            self.start(now);
            let session_conn = self.peers.get(&peer).and_then(|entry| {
                entry.session.as_ref().and_then(|state| match state.route {
                    Route::Relay(conn_id) => Some(conn_id),
                    Route::Direct(_) => None,
                })
            });
            let conn_id = session_conn.or_else(|| self.relay_client.discovered_conn_id(&peer));
            if let Some(conn_id) = conn_id {
                self.send_control_route(Route::Relay(conn_id), bytes, now);
            } else {
                let outputs = self.relay_client.discover(peer);
                self.push_relay_outputs(outputs);
            }
        } else {
            self.push(HybridOutput::Transmit(Transmit::new(
                chain.endpoint(),
                bytes,
            )));
        }
    }

    pub(crate) fn send_control_route(&mut self, route: Route, bytes: Bytes, _now: Duration) {
        match route {
            Route::Direct(endpoint) => {
                self.push(HybridOutput::Transmit(Transmit::new(endpoint, bytes)));
            }
            Route::Relay(conn_id) => {
                let outputs = self.relay_client.send_to_conn_id(conn_id, bytes);
                self.push_relay_outputs(outputs);
            }
        }
    }

    pub(crate) fn route_matches(&self, peer: NodeId, route: Route) -> bool {
        let Some(entry) = self.peers.get(&peer) else {
            return false;
        };
        match route {
            Route::Direct(endpoint) => entry
                .effective_chains()
                .iter()
                .any(|chain| !chain.is_relayed() && chain.endpoint() == endpoint),
            Route::Relay(_) => entry
                .effective_chains()
                .iter()
                .any(|chain| chain.is_relayed() && chain.endpoint() == self.relay_client.relay()),
        }
    }

    /// Starts discovery repair when a session exists on a relay chain whose
    /// conn_id never resolved — for example because discovery completed before
    /// the peer finished registering. While a query is in flight the relay
    /// client coalesces repeats, so this is cheap; permanent retry cadence is
    /// owned by the ping driver.
    pub(crate) fn ensure_discovery(&mut self, peer: NodeId) {
        let relay = self.relay_client.relay();
        let needs = self.peers.get(&peer).is_some_and(|entry| {
            entry.session.is_some()
                && entry
                    .effective_chains()
                    .iter()
                    .any(|chain| chain.is_relayed() && chain.endpoint() == relay)
        });
        if needs
            && self.relay_client.is_registered()
            && self.relay_client.discovered_conn_id(&peer).is_none()
        {
            let outputs = self.relay_client.discover(peer);
            self.push_relay_outputs(outputs);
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
            let now = self.now;
            self.send_control_route(route, tagged(TAG_RESP, &resp), now);
            self.send_control_route(route, confirm, now);
        }
    }

    /// The runtime chain evidenced by one authenticated INIT arrival route.
    /// Relay conn_ids are routing hints, not chain endpoints: the chain is
    /// always the configured relay endpoint with its relay marker (CX-1).
    pub(crate) fn arrival_chain(route: Route, relay: SocketAddr) -> Chain {
        match route {
            Route::Direct(endpoint) => Chain::direct(endpoint),
            Route::Relay(_) => Chain::relayed(relay),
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
