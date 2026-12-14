use super::state::*;
use super::wire::*;
use crate::HybridOutput;
use crate::addrs::encode_chains;
use crate::config::PING_INTERVAL;
use crate::measure::DirectState;
use lattice_link_contract::Transmit;
use lattice_link_contract::{Chain, NodeId, PeerState};
use lattice_link_crypto::{ControlRecord, Hello, allocate_session_index};
use std::collections::BTreeSet;
use std::time::Duration;

enum RelayInitDrive {
    Sent,
    WaitingDiscovery,
    FailedOver,
}

impl HybridEngine {
    pub(crate) fn prepare_initiation(
        &mut self,
        peer: NodeId,
        now: Duration,
    ) -> Option<(Vec<Chain>, Chain, Hello, HybridEntropy)> {
        let pinned = self.pins.contains(&peer);
        let entry = self.peers.get(&peer)?;
        let half_open = self
            .peers
            .values()
            .filter(|entry| entry.initiating.is_some())
            .count();
        // A live session normally blocks re-initiation. The exceptions are
        // the CX-57 recovery path — a peer already declared `lost` may be
        // re-bootstrapped even while its stale session keys are still
        // installed — and the CX-69 staleness path: once no authenticated
        // control record has arrived for `SESSION_STALE`, the installed
        // session no longer blocks, because a peer that rebooted and forgot
        // its keys could otherwise never be re-established before
        // `LOST_TIMEOUT`. The stale session is replaced when the new
        // handshake completes; until then it keeps serving pings.
        if !pinned
            || entry.session_blocks_initiation(now)
            || entry.initiating.is_some()
            || half_open >= MAX_HALF_OPEN
        {
            return None;
        }
        let relay = self.relay_client.relay();
        // Deterministic failover ordering: every initiation-viable chain of
        // the effective set, external first then learned, deduplicated. An
        // unproven direct chain is initiation-viable (CX-58); a relayed chain
        // is viable only at the one configured relay endpoint.
        let queue: Vec<Chain> = entry
            .effective_chains()
            .into_iter()
            .filter(|chain| !chain.is_relayed() || chain.endpoint() == relay)
            .collect();
        let chain = queue.first().copied()?;
        let previous = entry.previous_index;
        self.next_hello_counter = self.next_hello_counter.wrapping_add(1);
        let counter = self.next_hello_counter;
        let draw = (self.entropy)();
        if self.boot == 0 {
            self.boot = draw.boot.max(1);
        }
        let index = allocate_session_index(draw.session_candidate, previous);
        Some((
            queue,
            chain,
            Hello::new(self.local, self.boot, counter, index),
            draw,
        ))
    }

    pub(crate) fn ensure_initiation(&mut self, peer: NodeId, now: Duration) {
        let Some((queue, chain, hello, draw)) = self.prepare_initiation(peer, now) else {
            return;
        };
        let started = self
            .noise
            .start_initiator(&self.key, hello, &peer, draw.entropy);
        let Ok((handshake, body)) = started else {
            return;
        };
        let frame = tagged(TAG_INIT, &body);
        if let Some(entry) = self.peers.get_mut(&peer) {
            entry.initiating = Some(Initiating {
                handshake,
                frame,
                chain,
                queue,
                attempts: 0,
                next_retry: now,
                chain_started: now,
            });
            // CX-57: a fresh initiation is what lifts a timeout-driven `lost`
            // peer back into `connecting` — the unconfirmed connecting clock
            // restarts here, and stale confirmed-traffic evidence is dropped
            // so the connecting state is honest; if the stale session being
            // replaced still proves alive, its next authenticated record
            // re-confirms the peer on its own. For a peer not yet lost the
            // CX-69 staleness path is admission-only: the confirmed-traffic
            // evidence is kept, so presentation still follows CX-61 and
            // `LOST_TIMEOUT` while the replacement handshake runs.
            entry.retry_init_at = None;
            if entry.state == PeerState::Lost {
                entry.connecting_since = now;
                entry.last_confirmed = None;
            }
        }
        self.refresh(peer);
        self.drive_initiation(peer, now);
    }

    pub(crate) fn drive_handshake_timers(&mut self, now: Duration) {
        let peers: Vec<NodeId> = self
            .peers
            .iter()
            .filter_map(|(peer, entry)| {
                entry
                    .initiating
                    .as_ref()
                    .is_some_and(|init| now >= init.next_retry)
                    .then_some(*peer)
            })
            .collect();
        for peer in peers {
            self.drive_initiation(peer, now);
        }
        // RESP-failure restarts: the consumed handshake is replaced by a
        // bounded fresh initiation with a new session index. The gate
        // mirrors prepare_initiation admission (CX-57, CX-69): a live
        // session blocks the restart only while it is fresh.
        let restarts: Vec<NodeId> = self
            .peers
            .iter()
            .filter_map(|(peer, entry)| {
                (entry.retry_init_at.is_some_and(|at| now >= at)
                    && !entry.session_blocks_initiation(now)
                    && entry.initiating.is_none())
                .then_some(*peer)
            })
            .collect();
        for peer in restarts {
            self.ensure_initiation(peer, now);
            // A restart that cannot start must not leave a permanently-past
            // deadline advertised: the owner would wake immediately forever.
            // Admission failures here are either permanent for this stint or
            // indistinguishable from them at this boundary; a later CX-57
            // trigger may start a fresh bounded stint.
            if let Some(entry) = self.peers.get_mut(&peer)
                && entry.initiating.is_none()
            {
                entry.retry_init_at = None;
            }
            self.refresh(peer);
        }
    }

    /// Chain failover: the current chain exhausted its bounded retry budget
    /// without completing the handshake, so the next viable chain of the
    /// deterministic snapshot ordering takes over with a fresh bounded
    /// budget. Returns false when the queue is exhausted — the half-open
    /// state closes and only a fresh initiation trigger (CX-57) starts
    /// another stint.
    pub(crate) fn failover_initiation(&mut self, peer: NodeId, now: Duration) -> bool {
        let next = self
            .peers
            .get(&peer)
            .and_then(|entry| entry.initiating.as_ref())
            .and_then(|init| {
                let pos = init
                    .queue
                    .iter()
                    .position(|candidate| *candidate == init.chain)
                    .unwrap_or(0);
                init.queue.get(pos.saturating_add(1)).copied()
            });
        let Some(next) = next else {
            if let Some(entry) = self.peers.get_mut(&peer) {
                entry.initiating = None;
            }
            self.refresh(peer);
            return false;
        };
        if let Some(entry) = self.peers.get_mut(&peer)
            && let Some(init) = entry.initiating.as_mut()
        {
            init.chain = next;
            init.attempts = 0;
            init.next_retry = now;
            init.chain_started = now;
        }
        true
    }

    pub(crate) fn drive_initiation(&mut self, peer: NodeId, now: Duration) {
        let Some((frame, chain, attempts)) = self.peers.get(&peer).and_then(|entry| {
            entry
                .initiating
                .as_ref()
                .map(|init| (init.frame.clone(), init.chain, init.attempts))
        }) else {
            return;
        };
        if now
            < self
                .peers
                .get(&peer)
                .and_then(|entry| entry.initiating.as_ref().map(|init| init.next_retry))
                .unwrap_or(Duration::MAX)
            && attempts != 0
        {
            return;
        }
        if attempts >= MAX_HANDSHAKE_ATTEMPTS {
            if self.failover_initiation(peer, now) {
                self.drive_initiation(peer, now);
            }
            return;
        }
        let sent = if chain.is_relayed() {
            match self.drive_relayed_initiation(peer, frame, now) {
                RelayInitDrive::Sent => true,
                RelayInitDrive::WaitingDiscovery => false,
                RelayInitDrive::FailedOver => return,
            }
        } else {
            self.push(HybridOutput::Transmit(Transmit::new(
                chain.endpoint(),
                frame,
            )));
            true
        };
        // Only a transmitted INIT consumes the bounded attempt budget:
        // while relay discovery is unresolved nothing was sent, so ordinary
        // discovery latency or loss must not exhaust the budget before the
        // first handshake byte exists. The chain nevertheless has its own
        // RELAY_DISCOVERY_WAIT failover budget, and the next initiation
        // check is scheduled either way so discovery repair is re-driven.
        if let Some(entry) = self.peers.get_mut(&peer)
            && let Some(init) = entry.initiating.as_mut()
        {
            if sent {
                init.attempts = init.attempts.saturating_add(1);
            }
            init.next_retry = now.saturating_add(HANDSHAKE_RETRY);
        }
    }

    fn drive_relayed_initiation(
        &mut self,
        peer: NodeId,
        frame: bytes::Bytes,
        now: Duration,
    ) -> RelayInitDrive {
        self.start(now);
        if self.relay_client.is_registered()
            && let Some(conn_id) = self.relay_client.discovered_conn_id(&peer)
        {
            self.send_control_route(Route::Relay(conn_id), frame, now);
            return RelayInitDrive::Sent;
        }
        let discovery_expired = self
            .peers
            .get(&peer)
            .and_then(|entry| entry.initiating.as_ref())
            .is_some_and(|init| now.saturating_sub(init.chain_started) >= RELAY_DISCOVERY_WAIT);
        if discovery_expired {
            if self.failover_initiation(peer, now) {
                self.drive_initiation(peer, now);
            }
            return RelayInitDrive::FailedOver;
        }
        let outputs = self.relay_client.discover(peer);
        self.push_relay_outputs(outputs);
        RelayInitDrive::WaitingDiscovery
    }

    /// Timer-driven per-peer maintenance: expired pings count as missed, due
    /// pings go out on every pingable chain, selection and peer state advance.
    pub(crate) fn drive_peer_timers(&mut self, now: Duration) {
        let peers: Vec<NodeId> = self.peers.keys().copied().collect();
        for peer in peers {
            if let Some(entry) = self.peers.get_mut(&peer) {
                for meas in entry.meas.values_mut() {
                    meas.expire(now);
                }
                // A previously-up direct chain that just died re-dirties
                // addr-exchange even while other direct chains stay up
                // (CX-24): the death may reflect a changed NAT mapping, so
                // the peer should hear the own chains again.
                let ups: BTreeSet<Chain> = entry
                    .meas
                    .iter()
                    .filter_map(|(chain, meas)| {
                        (!chain.is_relayed() && meas.direct_state(now) == DirectState::Up)
                            .then_some(*chain)
                    })
                    .collect();
                if entry.direct_ups.iter().any(|chain| !ups.contains(chain)) {
                    entry.addr_dirty = true;
                }
                entry.direct_ups = ups;
            }
            self.drive_pings(peer, now);
            self.drive_confirm(peer, now);
            self.drive_addr_exchange(peer, now);
            self.refresh(peer);
        }
    }

    /// Retransmits the session CONFIRM on the ping cadence until the peer's
    /// own CONFIRM arrives, bounded per session (H1). Both initial CONFIRMs
    /// can be lost to ordinary UDP loss; without retransmission both sides
    /// would keep a cryptographically valid session whose payload gate never
    /// opens. Each retransmit is freshly sealed — never a bit-identical
    /// replay of the first frame — so send-counter monotonicity and the
    /// peer's replay window are untouched (CX-35). The cadence advances even
    /// when no route currently resolves, so a missing route never busy-fires.
    pub(crate) fn drive_confirm(&mut self, peer: NodeId, now: Duration) {
        let due = self.peers.get(&peer).is_some_and(|entry| {
            self.pins.contains(&peer)
                && entry.session.as_ref().is_some_and(|state| {
                    !state.peer_confirmed
                        && state.confirm_resends < MAX_CONFIRM_RESENDS
                        && now >= state.next_confirm
                })
        });
        if !due {
            return;
        }
        if let Some(entry) = self.peers.get_mut(&peer)
            && let Some(state) = entry.session.as_mut()
        {
            state.next_confirm = now.saturating_add(PING_INTERVAL);
            state.confirm_resends = state.confirm_resends.saturating_add(1);
        }
        let target = self.peers.get(&peer).and_then(|entry| {
            entry.selected.or_else(|| {
                let route = entry.session.as_ref()?.route;
                Self::route_chain(entry, route, self.relay_client.relay())
            })
        });
        let Some(chain) = target else {
            return;
        };
        self.send_record_on_chain(peer, chain, &ControlRecord::Confirm, now);
    }

    /// Sends one authenticated addr-exchange on the ping cadence while the
    /// peer needs one (CX-24): until a direct chain first comes up, and again
    /// when the own-chains set changed or every direct chain is down — which
    /// covers the previously-up direct death case because cadence sending
    /// stops only while some direct chain is up. The record travels on the
    /// selected chain when one exists, else on the session's bootstrap route,
    /// so it reaches the peer over whichever path is currently proven.
    pub(crate) fn drive_addr_exchange(&mut self, peer: NodeId, now: Duration) {
        let send = self.peers.get(&peer).is_some_and(|entry| {
            if entry.session.is_none() || !self.pins.contains(&peer) || now < entry.next_addr_send {
                return false;
            }
            let any_direct_up = entry.meas.iter().any(|(chain, meas)| {
                !chain.is_relayed() && meas.direct_state(now) == DirectState::Up
            });
            !any_direct_up || entry.addr_dirty
        });
        if !send {
            return;
        }
        // The cadence advances whether or not a route currently exists, so a
        // missing route never busy-fires the deadline; the next cadence
        // retries after chain changes.
        if let Some(entry) = self.peers.get_mut(&peer) {
            entry.next_addr_send = now.saturating_add(PING_INTERVAL);
        }
        let target = self.peers.get(&peer).and_then(|entry| {
            entry.selected.or_else(|| {
                let route = entry.session.as_ref()?.route;
                Self::route_chain(entry, route, self.relay_client.relay())
            })
        });
        let Some(chain) = target else {
            return;
        };
        if let Some(entry) = self.peers.get_mut(&peer) {
            entry.addr_dirty = false;
        }
        let chains = self.own_chains();
        self.send_record_on_chain(
            peer,
            chain,
            &ControlRecord::AddrExchange(encode_chains(&chains)),
            now,
        );
    }
}
