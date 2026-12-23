//! Relay routes: registration, inbound relay datagrams, and route ownership.

use super::state::*;
use super::wire::*;
use crate::HybridOutput;
use crate::measure::ChainMeas;
use bytes::Bytes;
use lattice_link_contract::{Chain, NodeId, Transmit};
use lattice_relay_proto::{RelayFrame, is_relay_datagram, worker_tag};
use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::time::Duration;

impl HybridEngine {
    /// Splits relay datagrams from peer datagrams. Only a relay this engine
    /// registers at or has a chain through may open a relayed route.
    pub(crate) fn handle_datagram(&mut self, from: SocketAddr, bytes: Bytes) {
        let relayed = bytes.first().is_some_and(|first| is_relay_datagram(*first));
        if !relayed || !self.is_relay(from) {
            self.handle_connectivity(Route::Direct(from), bytes);
            return;
        }
        let Ok(frame) = RelayFrame::<NodeId>::decode(&bytes) else {
            return;
        };
        let (end, payload) = match frame {
            RelayFrame::ByWorker { tag, payload } => (RelayEnd::Worker(tag), payload),
            RelayFrame::ByClient { client, payload } if self.is_own_relay(from) => {
                (RelayEnd::Client(client), payload)
            }
            frame => return self.handle_challenge(from, &frame),
        };
        let route = Route::Relay(RelayRoute { relay: from, end });
        self.handle_connectivity(route, payload);
    }

    fn is_own_relay(&self, address: SocketAddr) -> bool {
        self.registration
            .as_ref()
            .is_some_and(|registration| registration.relay() == address)
    }

    fn is_relay(&self, address: SocketAddr) -> bool {
        self.is_own_relay(address)
            || self.peers.values().any(|entry| {
                entry
                    .chains
                    .iter()
                    .chain(&entry.learned)
                    .any(|chain| chain.is_relayed() && chain.endpoint() == address)
            })
    }

    /// Feeds a challenge to the registration. A new observed address or a
    /// completed registration changes the own chains (CX-30).
    fn handle_challenge(&mut self, from: SocketAddr, frame: &RelayFrame<NodeId>) {
        let now = self.now;
        let Some(registration) = self.registration.as_mut() else {
            return;
        };
        let before = (registration.observed(), registration.is_registered());
        let transmit = registration.handle(from, frame, now);
        let changed = before != (registration.observed(), registration.is_registered());
        if let Some(action) = transmit {
            self.push(HybridOutput::Transmit(transmit_of(action)));
        }
        if changed {
            self.dirty_addr_exchange();
        }
    }

    /// Sends the register that is due, if any (CX-17).
    pub(crate) fn drive_registration(&mut self, now: Duration) {
        if let Some(action) = self.registration.as_mut().and_then(|reg| reg.tick(now)) {
            self.push(HybridOutput::Transmit(transmit_of(action)));
        }
    }

    pub(crate) fn reset_registration(&mut self, now: Duration) {
        if let Some(registration) = self.registration.as_mut() {
            let action = registration.reset(now);
            self.push(HybridOutput::Transmit(transmit_of(action)));
        }
    }

    pub(crate) fn send_control_route(&mut self, route: Route, bytes: Bytes) {
        let transmit = match route {
            Route::Direct(endpoint) => Transmit::new(endpoint, bytes),
            Route::Relay(RelayRoute { relay, end }) => {
                let frame = match end {
                    RelayEnd::Worker(tag) => RelayFrame::<NodeId>::ByWorker {
                        tag,
                        payload: bytes,
                    },
                    RelayEnd::Client(client) => RelayFrame::ByClient {
                        client,
                        payload: bytes,
                    },
                };
                Transmit::new(relay, frame.encode())
            }
        };
        self.push(HybridOutput::Transmit(transmit));
    }

    /// The route a session uses on one of the peer's chains. A dial chain
    /// goes by the worker tag; a chain only the client route gives goes by the
    /// client address (CX-78). When both work, two workers dialled each other
    /// through one relay: the lower `peer_id` sends by tag and the higher one
    /// by address, so their routes never swap back and forth.
    pub(crate) fn route_for_chain(
        &self,
        peer: NodeId,
        entry: &PeerEntry,
        chain: Chain,
    ) -> Option<Route> {
        let dial = entry.dial_chains().contains(&chain);
        let client = entry
            .client_route
            .filter(|(relay, _)| chain.is_relayed() && chain.endpoint() == *relay);
        match client {
            Some((relay, client)) if !dial || peer < self.local => {
                let end = RelayEnd::Client(client);
                Some(Route::Relay(RelayRoute { relay, end }))
            }
            _ => dial.then(|| Self::dial_route(peer, chain)),
        }
    }

    /// The route that starts a session on `chain`: a relayed chain names the
    /// relay, and the peer's tag names the worker there (CX-72).
    pub(crate) fn dial_route(peer: NodeId, chain: Chain) -> Route {
        if chain.is_relayed() {
            Route::Relay(RelayRoute {
                relay: chain.endpoint(),
                end: RelayEnd::Worker(worker_tag(peer.as_ref())),
            })
        } else {
            Route::Direct(chain.endpoint())
        }
    }

    /// The installed chain a receive route belongs to, if any. It selects the
    /// chain being measured but never authenticates the record (CX-19).
    pub(crate) fn chain_for_route(entry: &PeerEntry, route: Route) -> Option<Chain> {
        let (endpoint, relayed) = match route {
            Route::Direct(endpoint) => (endpoint, false),
            Route::Relay(relayed) => (relayed.relay, true),
        };
        entry
            .effective_chains()
            .into_iter()
            .find(|chain| chain.is_relayed() == relayed && chain.endpoint() == endpoint)
    }

    /// Whether `route` could carry traffic of `peer`. A client address is not
    /// a property of any installed chain, so only the keys decide there.
    pub(crate) fn route_matches(&self, peer: NodeId, route: Route) -> bool {
        let Some(entry) = self.peers.get(&peer) else {
            return false;
        };
        match route {
            Route::Relay(RelayRoute {
                end: RelayEnd::Client(_),
                ..
            }) => true,
            Route::Relay(RelayRoute {
                end: RelayEnd::Worker(tag),
                ..
            }) => tag == worker_tag(peer.as_ref()) && Self::chain_for_route(entry, route).is_some(),
            Route::Direct(_) => Self::chain_for_route(entry, route).is_some(),
        }
    }

    /// Moves the client route to the newest authenticated record (CX-78). A
    /// record by tag changes nothing: the tag names the worker at any address.
    pub(crate) fn follow_route(&mut self, peer: NodeId, route: Route, counter: u64) {
        let now = self.now;
        let Route::Relay(RelayRoute {
            relay,
            end: RelayEnd::Client(client),
        }) = route
        else {
            return;
        };
        let Some(entry) = self.peers.get_mut(&peer) else {
            return;
        };
        if counter < entry.relay_counter {
            return;
        }
        entry.relay_counter = counter;
        if entry.client_route != Some((relay, client)) {
            let before = Self::direct_endpoints(entry);
            entry.client_route = Some((relay, client));
            Self::sync_meas(entry, &before, now);
        }
    }

    pub(crate) fn direct_endpoints(entry: &PeerEntry) -> BTreeSet<SocketAddr> {
        entry
            .effective_chains()
            .iter()
            .filter(|chain| !chain.is_relayed())
            .map(|chain| chain.endpoint())
            .collect()
    }

    /// Matches measurement entries to the effective chains. Only a direct
    /// endpoint that is new since `before` enters `punching` (CX-24).
    pub(crate) fn sync_meas(entry: &mut PeerEntry, before: &BTreeSet<SocketAddr>, now: Duration) {
        let effective = entry.effective_chains();
        entry.meas.retain(|chain, _| effective.contains(chain));
        for chain in effective {
            let new_direct = !chain.is_relayed() && !before.contains(&chain.endpoint());
            entry.meas.entry(chain).or_insert_with(|| ChainMeas {
                next_ping: now,
                punching_since: new_direct.then_some(now),
                ..ChainMeas::default()
            });
        }
    }
}
