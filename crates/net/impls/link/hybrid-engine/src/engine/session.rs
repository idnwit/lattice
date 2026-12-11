use super::state::*;
use super::wire::*;
use crate::config::PING_INTERVAL;
use crate::measure::ChainMeas;
use bytes::Bytes;
use lattice_link_contract::NodeId;
use lattice_link_crypto::{ControlRecord, ControlSession, Hello};
use std::time::Duration;

impl HybridEngine {
    pub(crate) fn install_responder_session(
        &mut self,
        peer: NodeId,
        hello: Hello,
        body: &[u8],
        mut session: ControlSession,
        resp_body: &[u8],
        route: Route,
    ) {
        let index = session.session_index();
        let Ok(confirm_body) = session.seal(&ControlRecord::Confirm) else {
            return;
        };
        let confirm = tagged_index(TAG_DATA, index, &confirm_body);
        let now = self.now;
        let relay = self.relay_client.relay();
        // Admission is pin-based under CX-56, while `remove_peer` deliberately
        // drops runtime state without removing the pin. An authenticated INIT
        // after such a removal therefore recreates the runtime entry before
        // any session-index routing evidence or responder bytes can exist.
        let entry = self
            .peers
            .entry(peer)
            .or_insert_with(|| PeerEntry::lost(now));
        Self::record_arrival_evidence(entry, Self::arrival_chain(route, relay));
        if let Some(old) = entry.clear_security(now) {
            Self::remove_session_index(&mut self.session_indices, old, peer);
        }
        entry.newest_hello = Some(hello);
        entry.replay_init = Some((
            Bytes::copy_from_slice(body),
            Bytes::copy_from_slice(resp_body),
            confirm.clone(),
        ));
        entry.session = Some(SessionState {
            session,
            route,
            peer_confirmed: false,
            confirm_resends: 0,
            next_confirm: now.saturating_add(PING_INTERVAL),
        });
        entry.previous_index = index;
        entry.resp_failures = 0;
        Self::init_meas(entry, now);
        Self::insert_session_index(&mut self.session_indices, (index, route), peer);
        self.send_control_route(route, tagged(TAG_RESP, resp_body), now);
        self.send_control_route(route, confirm, now);
        self.ensure_discovery(peer);
        self.refresh(peer);
    }

    /// Installs fresh per-chain measurement entries at session establishment.
    ///
    /// The first ping on every chain is due immediately, so the next timer or
    /// I/O-ready observation sends it without waiting one full interval; the
    /// ping itself is the NAT keepalive and punch probe (CX-6).
    pub(crate) fn init_meas(entry: &mut PeerEntry, now: Duration) {
        entry.meas = entry
            .effective_chains()
            .into_iter()
            .map(|chain| {
                // A runtime-learned direct endpoint starts in `punching`: the
                // authenticated addr-exchange is what brought it here, and the
                // first ping is the punch. External chains stay `down` until
                // authenticated traffic arrives.
                let punching = !chain.is_relayed()
                    && entry.learned.contains(&chain)
                    && !entry.chains.contains(&chain);
                let meas = ChainMeas {
                    next_ping: now,
                    punching_since: punching.then_some(now),
                    ..ChainMeas::default()
                };
                (chain, meas)
            })
            .collect();
    }

    pub(crate) fn cached_init_peer(&self, route: Route, body: &[u8]) -> Option<NodeId> {
        self.peers.iter().find_map(|(peer, entry)| {
            let (init, _, _) = entry.replay_init.as_ref()?;
            (init.as_ref() == body && self.pins.contains(peer) && self.route_matches(*peer, route))
                .then_some(*peer)
        })
    }

    pub(crate) fn allow_init(&mut self, route: Route) -> bool {
        let now = self.now;
        self.init_rates
            .retain(|_, rate| now < rate.window_start.saturating_add(INIT_WINDOW));
        if let Some(rate) = self.init_rates.get_mut(&route) {
            if rate.count >= MAX_INITS_PER_WINDOW {
                return false;
            }
            rate.count = rate.count.saturating_add(1);
            return true;
        }
        if self.init_rates.len() >= MAX_INIT_SOURCES {
            return false;
        }
        self.init_rates.insert(
            route,
            InitRate {
                window_start: now,
                count: 1,
            },
        );
        true
    }

    pub(crate) fn handle_init(&mut self, route: Route, body: &[u8]) {
        // Every well-formed INIT frame — fresh, replayed, or junk — is
        // admitted through the same per-route rate window before anything is
        // answered. The replay cache exists so a legitimate initiator whose
        // RESP was lost recovers fast; answering it without the window would
        // be unauthenticated amplification, because a replayed INIT costs
        // the attacker nothing yet elicits a RESP plus a CONFIRM forever.
        // Cache hits inside the window stay cheap (no Noise draw), so honest
        // retry recovery is unaffected.
        if !self.allow_init(route) {
            return;
        }
        if let Some(peer) = self.cached_init_peer(route, body) {
            self.send_replayed_init(peer, route, body);
            return;
        }
        let draw = (self.entropy)();
        let read = self.noise.read_init(&self.key, body, draw.entropy);
        let Ok((handshake, hello)) = read else {
            return;
        };
        let peer = hello.node();
        if peer == self.local || validate_identity(peer).is_err() || !self.pins.contains(&peer) {
            return;
        }
        // Boot ids are random uniqueness markers, not ordered timestamps: a
        // different boot is a fresh authenticated initiation, while only the
        // per-boot counter orders replays within the same boot. Treating random
        // boot ids as ordered would reject half of all legitimate reboots.
        let replayed = self.peers.get(&peer).is_some_and(|entry| {
            entry
                .newest_hello
                .is_some_and(|stored| hello.replays(&stored))
        });
        if replayed {
            self.send_replayed_init(peer, route, body);
            return;
        }

        // CX-39: when both sides initiate, the initiation by the bytewise
        // lower node id wins and the other half-open state is discarded.
        let outbound_exists = self
            .peers
            .get(&peer)
            .is_some_and(|entry| entry.initiating.is_some());
        if outbound_exists && peer > self.local {
            return;
        }
        let accepted = self.noise.write_response(handshake);
        let Ok((session, resp_body)) = accepted else {
            return;
        };
        self.install_responder_session(peer, hello, body, session, &resp_body, route);
    }

    pub(crate) fn handle_resp(&mut self, route: Route, body: &[u8], routing_peer: Option<NodeId>) {
        let Some(peer) = self.initiator_for_route(route, routing_peer) else {
            return;
        };
        if !self.route_matches(peer, route) {
            return;
        }
        let Some(initiating) = self
            .peers
            .get_mut(&peer)
            .and_then(|entry| entry.initiating.take())
        else {
            return;
        };
        let Ok(session) = self.noise.read_response(initiating.handshake, body) else {
            // snow consumes a handshake on error (CX-45), so the half-open
            // state is gone. A malformed or forged RESP must not end the
            // connecting stint permanently: a bounded number of fresh
            // initiations — each with a new session index — is scheduled on
            // the handshake-retry cadence. Beyond the bound the peer waits
            // for a real CX-57 trigger, so a persistent forger cannot cause
            // unbounded Noise work.
            let now = self.now;
            if let Some(entry) = self.peers.get_mut(&peer) {
                entry.resp_failures = entry.resp_failures.saturating_add(1);
                if entry.resp_failures <= MAX_RESP_RESTARTS {
                    entry.retry_init_at = Some(now.saturating_add(HANDSHAKE_RETRY));
                }
            }
            self.refresh(peer);
            return;
        };
        let index = session.session_index();
        let now = self.now;
        if let Some(entry) = self.peers.get_mut(&peer) {
            if let Some(old) = entry.clear_security(now) {
                Self::remove_session_index(&mut self.session_indices, old, peer);
            }
            entry.session = Some(SessionState {
                session,
                route,
                peer_confirmed: false,
                confirm_resends: 0,
                next_confirm: now.saturating_add(PING_INTERVAL),
            });
            entry.previous_index = index;
            entry.resp_failures = 0;
            Self::init_meas(entry, now);
        }
        Self::insert_session_index(&mut self.session_indices, (index, route), peer);
        self.send_confirm(peer, route);
        self.ensure_discovery(peer);
        self.refresh(peer);
    }

    pub(crate) fn initiator_for_route(&self, route: Route, hint: Option<NodeId>) -> Option<NodeId> {
        let matches = |entry: &PeerEntry, peer: &NodeId| {
            let Some(init) = entry.initiating.as_ref() else {
                return false;
            };
            match (route, init.chain) {
                (Route::Direct(source), chain) => !chain.is_relayed() && chain.endpoint() == source,
                (Route::Relay(conn), chain) => {
                    chain.is_relayed() && self.relay_client.discovered_conn_id(peer) == Some(conn)
                }
            }
        };
        if let Some(peer) = hint
            && self
                .peers
                .get(&peer)
                .is_some_and(|entry| matches(entry, &peer))
        {
            return Some(peer);
        }
        self.peers
            .iter()
            .find_map(|(peer, entry)| matches(entry, peer).then_some(*peer))
    }

    pub(crate) fn send_confirm(&mut self, peer: NodeId, route: Route) {
        let frame = self.peers.get_mut(&peer).and_then(|entry| {
            entry
                .session
                .as_mut()
                .and_then(|state| state.session.seal(&ControlRecord::Confirm).ok())
        });
        let Some(frame) = frame else {
            return;
        };
        let index = self
            .peers
            .get(&peer)
            .and_then(|entry| entry.session.as_ref())
            .map(|state| state.session.session_index());
        let Some(index) = index else {
            return;
        };
        let now = self.now;
        self.send_control_route(route, tagged_index(TAG_DATA, index, &frame), now);
    }
}
