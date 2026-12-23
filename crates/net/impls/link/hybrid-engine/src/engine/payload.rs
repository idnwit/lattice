use super::state::*;
use super::wire::*;
use crate::HybridOutput;
use crate::measure::DirectState;
use bytes::Bytes;
use lattice_link_contract::{Chain, MAX_DATAGRAM, NodeId};
use lattice_link_crypto::is_init_len;
use lattice_relay_proto::worker_tag;

impl HybridEngine {
    pub(crate) fn handle_connectivity(&mut self, route: Route, bytes: Bytes) {
        let Some((&first, body)) = bytes.split_first() else {
            return;
        };
        if first & PAYLOAD_BIT != 0 {
            self.handle_payload(route, bytes);
            return;
        }
        if bytes.len() > MAX_CONTROL_DATAGRAM {
            return;
        }
        match first {
            TAG_INIT if is_init_len(body.len()) => self.handle_init(route, body),
            TAG_RESP if body.len() == RESP_BODY_LEN => self.handle_resp(route, body),
            // After the index a control frame carries at least an 8-byte
            // counter and a 16-byte AEAD tag; shorter wire data is malformed,
            // not evidence of an unknown session.
            TAG_DATA if body.len() >= INDEX_LEN + 24 => self.handle_data(route, body),
            TAG_UNKNOWN_INDEX if body.len() == INDEX_LEN => {
                // UNKNOWN_INDEX is never authoritative (CX-40): receiving one
                // changes no peer, session, candidate, or path state.
            }
            _ => {}
        }
    }

    /// Inbound upper-layer payload is attributed only inside a confirmed
    /// control session (CX-33) and only when it arrives on a route that peer
    /// is currently live on. On a direct route that is a direct chain proven
    /// by recent authenticated traffic. On a relay route see
    /// [`Self::relay_route_owned`]; zero matches are ordinary UDP loss and
    /// multiple matches are ambiguous, hence dropped alike (CX-67). Payload
    /// bytes themselves stay opaque and are never control evidence.
    pub(crate) fn handle_payload(&mut self, route: Route, bytes: Bytes) {
        if bytes.len() > MAX_DATAGRAM {
            return;
        }
        match route {
            Route::Direct(_) => self.handle_direct_payload(route, bytes),
            Route::Relay(relayed) => self.handle_relayed_payload(relayed, bytes),
        }
    }

    /// Direct-route payload attribution: the first pinned confirmed peer
    /// whose direct chain for this endpoint is proven up by recent
    /// authenticated traffic. Direct endpoints authenticate through the
    /// transport source address, so no further evidence is needed.
    fn handle_direct_payload(&mut self, route: Route, bytes: Bytes) {
        let now = self.now;
        let found = self.peers.iter().find_map(|(peer, entry)| {
            let session = entry.session.as_ref()?;
            if !self.pins.contains(peer) || !session.peer_confirmed {
                return None;
            }
            let chain = Self::chain_for_route(entry, route)?;
            entry
                .meas
                .get(&chain)
                .is_some_and(|meas| meas.direct_state(now) == DirectState::Up)
                .then_some(*peer)
        });
        if let Some(peer) = found {
            self.push(HybridOutput::Datagram { peer, bytes });
        }
    }

    /// Delivery requires exactly one pinned confirmed peer on the route.
    fn handle_relayed_payload(&mut self, route: RelayRoute, bytes: Bytes) {
        let matches: Vec<NodeId> = self
            .peers
            .iter()
            .filter(|(peer, entry)| {
                self.pins.contains(peer)
                    && entry.session.as_ref().is_some_and(|s| s.peer_confirmed)
                    && self.relay_route_owned(**peer, entry, route)
            })
            .map(|(peer, _)| *peer)
            .collect();
        if let [peer] = matches.as_slice() {
            self.push(HybridOutput::Datagram { peer: *peer, bytes });
        }
    }

    /// Whether an authenticated session of `peer` runs on this relay route:
    /// its current client address, or its tag at a relay that carried the
    /// session bootstrap or an authenticated record.
    fn relay_route_owned(&self, peer: NodeId, entry: &PeerEntry, route: RelayRoute) -> bool {
        match route.end {
            RelayEnd::Client(client) => entry.client_route == Some((route.relay, client)),
            RelayEnd::Worker(tag) => {
                let chain = Chain::relayed(route.relay);
                tag == worker_tag(peer.as_ref())
                    && (entry
                        .session
                        .as_ref()
                        .is_some_and(|s| s.route == Route::Relay(route))
                        || entry
                            .meas
                            .get(&chain)
                            .is_some_and(|m| m.last_auth.is_some()))
            }
        }
    }
}
