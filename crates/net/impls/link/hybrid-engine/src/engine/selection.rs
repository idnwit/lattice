use super::state::*;
use crate::HybridOutput;
use crate::config::{FRESH_WINDOW, LOST_TIMEOUT, RTT_MARGIN, STALL_THRESHOLD, SWITCH_HOLDDOWN};
use crate::measure::DirectState;
use lattice_link_contract::{Chain, NodeId, PeerState};
use std::net::SocketAddr;
use std::time::Duration;

impl HybridEngine {
    /// Every deadline one peer still owes: handshake retry, ping cadence,
    /// pong expiry, chain-down, freshness/stall/lost and holddown transitions.
    /// Only deadlines that would still cause a change are included.
    pub(crate) fn peer_deadlines(&self, peer: NodeId, entry: &PeerEntry) -> Vec<Duration> {
        let now = self.now;
        let mut out = Vec::new();
        if let Some(init) = entry.initiating.as_ref() {
            out.push(init.next_retry);
        }
        // Same admission gate as the restart driver in
        // drive_handshake_timers (CX-57): a stale session defers the
        // restart deadline only while the peer is not declared lost.
        if let Some(at) = entry.retry_init_at
            && (entry.session.is_none() || entry.state == PeerState::Lost)
            && entry.initiating.is_none()
        {
            out.push(at);
        }
        if let Some(state) = entry.session.as_ref()
            && !state.peer_confirmed
            && state.confirm_resends < MAX_CONFIRM_RESENDS
        {
            out.push(state.next_confirm);
        }
        if entry.session.is_some() {
            // The addr-exchange cadence is a real deadline only while a send
            // is still needed; otherwise it would busy-fire forever.
            let any_direct_up = entry.meas.iter().any(|(chain, meas)| {
                !chain.is_relayed() && meas.direct_state(now) == DirectState::Up
            });
            if !any_direct_up || entry.addr_dirty {
                out.push(entry.next_addr_send);
            }
            for meas in entry.meas.values() {
                out.push(meas.next_ping);
                out.extend(meas.next_expiry());
                out.extend(meas.down_at(now));
                out.extend(meas.punching_expiry(now));
            }
        }
        if entry.state != PeerState::Lost {
            let reference = entry.last_confirmed.unwrap_or(entry.connecting_since);
            out.push(reference.saturating_add(LOST_TIMEOUT));
        }
        if entry.state == PeerState::Stalled
            && let Some(last) = entry.last_confirmed
        {
            out.push(last.saturating_add(FRESH_WINDOW));
        }
        if entry.selected.is_some()
            && now.saturating_sub(entry.last_switch) < SWITCH_HOLDDOWN
            && self.switch_waiting(peer, entry)
        {
            out.push(entry.last_switch.saturating_add(SWITCH_HOLDDOWN));
        }
        out
    }

    /// Whether some candidate already beats the selected chain by the switch
    /// margin, so that the holddown expiry is a real deadline.
    pub(crate) fn switch_waiting(&self, peer: NodeId, entry: &PeerEntry) -> bool {
        let now = self.now;
        let Some(sel) = entry.selected else {
            return false;
        };
        let Some(best) = self.best_candidate(peer) else {
            return false;
        };
        if best == sel || !self.chain_candidate(entry, peer, sel, now) {
            return false;
        }
        Self::improvement(entry, sel, best)
    }

    pub(crate) fn start(&mut self, now: Duration) {
        if self.relay_started || !self.relay_enabled {
            return;
        }
        self.relay_started = true;
        self.relay_retry_at = None;
        let outputs = self.relay_client.connect(now);
        self.push_relay_outputs(outputs);
    }

    /// Restarts a disconnected relay registration on the connect-retry
    /// cadence. Loss during an ongoing connect is already retransmitted by the
    /// relay client; this owner clock covers outcomes that return the client
    /// to its disconnected state, such as a rejected proof after a lost accept.
    pub(crate) fn drive_relay_retry(&mut self, now: Duration) {
        if !self.relay_retry_at.is_some_and(|at| now >= at) {
            return;
        }
        self.relay_started = false;
        self.start(now);
    }

    pub(crate) fn relay_reconnect(&mut self, now: Duration) {
        if !self.relay_started {
            return;
        }
        let outputs = self.relay_client.disconnect();
        self.push_relay_outputs(outputs);
        self.relay_started = false;
        let relay_peers: Vec<NodeId> = self
            .peers
            .iter()
            .filter_map(|(peer, entry)| {
                matches!(
                    entry.session.as_ref().map(|s| s.route),
                    Some(Route::Relay(_))
                )
                .then_some(*peer)
            })
            .collect();
        for peer in relay_peers.iter().copied() {
            if let Some(entry) = self.peers.get_mut(&peer)
                && let Some(index) = entry.clear_security(now)
            {
                Self::remove_session_index(&mut self.session_indices, index, peer);
            }
            self.refresh(peer);
        }
        self.start(now);
        for peer in relay_peers {
            self.ensure_initiation(peer, now);
        }
    }

    pub(crate) fn publish_initial(&mut self, peer: NodeId) {
        let Some(entry) = self.peers.get(&peer) else {
            return;
        };
        if entry.state == PeerState::Lost {
            self.push(HybridOutput::Status {
                peer,
                state: PeerState::Lost,
            });
        }
    }

    /// The installed chain a receive route belongs to, if any. Relay conn_id
    /// evidence maps onto the peer's relayed chain at the one configured relay
    /// endpoint; it selects the chain being measured but never authenticates
    /// the record (CX-19).
    pub(crate) fn chain_for_route(&self, entry: &PeerEntry, route: Route) -> Option<Chain> {
        Self::route_chain(entry, route, self.relay_client.relay())
    }

    /// Borrow-free form of [`HybridEngine::chain_for_route`] for use while a
    /// peer entry is mutably borrowed.
    pub(crate) fn route_chain(entry: &PeerEntry, route: Route, relay: SocketAddr) -> Option<Chain> {
        match route {
            Route::Direct(endpoint) => entry
                .effective_chains()
                .into_iter()
                .find(|chain| !chain.is_relayed() && chain.endpoint() == endpoint),
            Route::Relay(_) => entry
                .effective_chains()
                .into_iter()
                .find(|chain| chain.is_relayed() && chain.endpoint() == relay),
        }
    }

    /// CX-28 relay-chain usability: the relay connection is live and discovery
    /// yields a conn_id for the peer.
    pub(crate) fn relay_usable(&self, peer: NodeId) -> bool {
        self.relay_client.is_registered() && self.relay_client.discovered_conn_id(&peer).is_some()
    }

    /// Whether a chain is a selection candidate: a direct chain when up, a
    /// relay chain when usable (CX-28).
    pub(crate) fn chain_candidate(
        &self,
        entry: &PeerEntry,
        peer: NodeId,
        chain: Chain,
        now: Duration,
    ) -> bool {
        if chain.is_relayed() {
            chain.endpoint() == self.relay_client.relay() && self.relay_usable(peer)
        } else {
            entry
                .meas
                .get(&chain)
                .is_some_and(|meas| meas.direct_state(now) == DirectState::Up)
        }
    }

    /// Deterministic candidate rank: chains with RTT samples always rank ahead
    /// of unsampled chains by lowest smoothed RTT (CX-8); among unsampled
    /// chains relayed ranks ahead of direct so bootstrapping prefers the relay
    /// while a direct chain is unproven. Chain order breaks exact ties.
    pub(crate) fn candidate_rank(entry: &PeerEntry, chain: Chain) -> (u8, Duration, u8, Chain) {
        let smoothed = entry.meas.get(&chain).and_then(|meas| meas.smoothed());
        match smoothed {
            Some(rtt) => (0, rtt, 0, chain),
            None => (1, Duration::ZERO, u8::from(!chain.is_relayed()), chain),
        }
    }

    /// The lowest-ranked up or usable chain of the peer (CX-8).
    pub(crate) fn best_candidate(&self, peer: NodeId) -> Option<Chain> {
        let now = self.now;
        let entry = self.peers.get(&peer)?;
        entry
            .effective_chains()
            .into_iter()
            .filter(|chain| self.chain_candidate(entry, peer, *chain, now))
            .min_by_key(|chain| Self::candidate_rank(entry, *chain))
    }

    /// Maintains the selected chain (CX-8, CX-21, CX-23): lowest smoothed RTT
    /// among candidates, immediate fallback when the selected chain leaves the
    /// candidate set, and hysteresis otherwise — a switch requires both an
    /// `RTT_MARGIN` improvement and `SWITCH_HOLDDOWN` since the last switch.
    /// A selected chain without samples treats any sampled candidate as an
    /// unbounded improvement; two unsampled chains never switch because no
    /// RTT improvement is measurable.
    pub(crate) fn reselect(&mut self, peer: NodeId) {
        let now = self.now;
        let best = self.best_candidate(peer);
        let Some(entry) = self.peers.get(&peer) else {
            return;
        };
        let current = entry
            .selected
            .filter(|sel| self.chain_candidate(entry, peer, *sel, now));
        let next = match (current, best) {
            (None, None) | (Some(_), None) => None,
            (None, Some(best)) => Some(best),
            (Some(sel), Some(best)) if sel == best => Some(sel),
            (Some(sel), Some(best)) => {
                let improvement = Self::improvement(entry, sel, best);
                let holddown = now.saturating_sub(entry.last_switch) >= SWITCH_HOLDDOWN;
                if improvement && holddown {
                    Some(best)
                } else {
                    Some(sel)
                }
            }
        };
        if next == entry.selected {
            return;
        }
        let changed = next.is_some();
        let Some(entry) = self.peers.get_mut(&peer) else {
            return;
        };
        entry.selected = next;
        if changed {
            entry.last_switch = now;
        }
    }

    /// Whether switching from `sel` to `best` is an RTT improvement beyond
    /// the margin (CX-21). A selected chain without samples treats any
    /// sampled candidate as unboundedly better; without two samples no
    /// improvement is measurable.
    pub(crate) fn improvement(entry: &PeerEntry, sel: Chain, best: Chain) -> bool {
        let rtts = |chain: Chain| entry.meas.get(&chain).and_then(|meas| meas.smoothed());
        match (rtts(sel), rtts(best)) {
            (Some(sel_rtt), Some(best_rtt)) => sel_rtt.saturating_sub(best_rtt) > RTT_MARGIN,
            (None, Some(_)) => true,
            _ => false,
        }
    }

    /// Evaluates the per-peer connection state of the spec table: `Connecting`
    /// before the first confirmed traffic, `Up` with traffic confirmed within
    /// reach, `Stalled` when the selected chain misses pongs beyond
    /// `STALL_THRESHOLD` while other traffic flows and the chain is not dead,
    /// and `Lost` after `LOST_TIMEOUT` unconfirmed or with no viable chain.
    /// Confirmed traffic is any authenticated control record on any chain
    /// (CX-9); evaluation uses only caller-supplied monotonic time.
    pub(crate) fn eval_state(&self, peer: NodeId) -> PeerState {
        let now = self.now;
        let pinned = self.pins.contains(&peer);
        let relay = self.relay_client.relay();
        let Some(entry) = self.peers.get(&peer) else {
            return PeerState::Lost;
        };
        // Viability is the bootstrap property: an installed chain exists that
        // initiation, ping and punch traffic can flow on. Strict CX-28
        // usability gates selection, not the peer-state attempt.
        let viable = entry
            .effective_chains()
            .iter()
            .any(|chain| !chain.is_relayed() || chain.endpoint() == relay);
        if !pinned || !viable {
            return PeerState::Lost;
        }
        let reference = entry.last_confirmed.unwrap_or(entry.connecting_since);
        if now.saturating_sub(reference) >= LOST_TIMEOUT {
            return PeerState::Lost;
        }
        let Some(last) = entry.last_confirmed else {
            return PeerState::Connecting;
        };
        let stalled = entry.selected.is_some_and(|sel| {
            let Some(meas) = entry.meas.get(&sel) else {
                return false;
            };
            let chain_alive = if sel.is_relayed() {
                self.relay_usable(peer)
            } else {
                meas.direct_state(now) == DirectState::Up
            };
            meas.missed > STALL_THRESHOLD && chain_alive && now.saturating_sub(last) < FRESH_WINDOW
        });
        if stalled {
            PeerState::Stalled
        } else {
            PeerState::Up
        }
    }

    pub(crate) fn refresh(&mut self, peer: NodeId) {
        self.reselect(peer);
        let next = self.eval_state(peer);
        let Some(entry) = self.peers.get_mut(&peer) else {
            return;
        };
        if entry.state == next {
            return;
        }
        entry.state = next;
        self.push(HybridOutput::Status { peer, state: next });
    }
}
