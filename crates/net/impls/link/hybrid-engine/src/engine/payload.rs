use super::state::*;
use super::wire::*;
use crate::HybridOutput;
use crate::measure::DirectState;
use bytes::Bytes;
use lattice_link_contract::{MAX_DATAGRAM, NodeId};

impl HybridEngine {
    pub(crate) fn handle_connectivity(
        &mut self,
        route: Route,
        bytes: Bytes,
        routing_peer: Option<NodeId>,
    ) {
        let Some((&first, body)) = bytes.split_first() else {
            return;
        };
        if first & PAYLOAD_BIT != 0 {
            self.handle_payload(route, bytes, routing_peer);
            return;
        }
        if bytes.len() > MAX_CONTROL_DATAGRAM {
            return;
        }
        match first {
            TAG_INIT if body.len() == INIT_BODY_LEN => self.handle_init(route, body),
            TAG_RESP if body.len() == RESP_BODY_LEN => self.handle_resp(route, body, routing_peer),
            // After the index a control frame carries at least an 8-byte
            // counter and a 16-byte AEAD tag; shorter wire data is malformed,
            // not evidence of an unknown session.
            TAG_DATA if body.len() >= INDEX_LEN + 24 => self.handle_data(route, body, routing_peer),
            TAG_UNKNOWN_INDEX if body.len() == INDEX_LEN => {
                // UNKNOWN_INDEX is never authoritative (CX-40): receiving one
                // changes no peer, session, candidate, or path state.
            }
            _ => {}
        }
    }

    /// Inbound upper-layer payload is attributed only inside a confirmed
    /// control session (CX-33) and only when it arrives on a chain the peer is
    /// currently live on. On a direct route that is a direct chain proven by
    /// recent authenticated traffic. On a relay route the arriving conn_id is
    /// itself the evidence: exactly one pinned confirmed peer must bind this
    /// conn_id through its own discovery or through the session bootstrap
    /// route — zero matches are ordinary UDP loss and multiple matches are
    /// ambiguous, hence dropped alike, because a deterministic first-match
    /// scan could otherwise misattribute one peer's payload to another or let
    /// any relay-registered sender speak as a pinned peer. Payload bytes
    /// themselves stay opaque and are never control evidence.
    pub(crate) fn handle_payload(
        &mut self,
        route: Route,
        bytes: Bytes,
        routing_peer: Option<NodeId>,
    ) {
        if bytes.len() > MAX_DATAGRAM {
            return;
        }
        match route {
            Route::Direct(_) => self.handle_direct_payload(route, bytes),
            Route::Relay(conn_id) => self.handle_relayed_payload(conn_id, bytes, routing_peer),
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
            let chain = self.chain_for_route(entry, route)?;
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

    /// Relayed payload attribution by exact conn_id evidence. The relay
    /// registration must be live, because conn_ids are connection-scoped.
    /// Candidates are pinned confirmed peers with an effective relayed chain
    /// at the configured relay that bind this exact conn_id — through their
    /// own resolved discovery or through the session bootstrap route. The
    /// relay client's `routing_peer` reverse lookup draws on the same
    /// discovery table as the first clause and is subsumed by it; the forward
    /// lookup is preferred because two peers maliciously resolved onto one
    /// conn_id must surface as ambiguity, not as whichever the reverse scan
    /// happens to find first. CX-28 usability is deliberately not a gate:
    /// the responder side of a relayed bootstrap legitimately has no
    /// discovery of the initiator, and the arriving conn_id is the evidence
    /// for this delivery. Delivery requires exactly one surviving peer.
    fn handle_relayed_payload(
        &mut self,
        conn_id: u32,
        bytes: Bytes,
        _routing_peer: Option<NodeId>,
    ) {
        if !self.relay_client.is_registered() {
            return;
        }
        let route = Route::Relay(conn_id);
        let matches: Vec<NodeId> = self
            .peers
            .iter()
            .filter_map(|(peer, entry)| {
                let session = entry.session.as_ref()?;
                if !self.pins.contains(peer) || !session.peer_confirmed {
                    return None;
                }
                self.chain_for_route(entry, route)?;
                let evidence = self.relay_client.discovered_conn_id(peer) == Some(conn_id)
                    || session.route == route;
                evidence.then_some(*peer)
            })
            .collect();
        if let [peer] = matches.as_slice() {
            self.push(HybridOutput::Datagram { peer: *peer, bytes });
        }
    }
}
