use crate::PairingEvent;
use crate::command::{Command, ConnKey, ConnTicket, Reply};
use crate::conn_state::ConnState;
use crate::identity::{
    HANDSHAKE_TIMEOUT, MAX_CONNECTION_STATES, MAX_LIVE_CONNS_PER_PEER, QuicIdentity,
    endpoint_config,
};
use crate::signal::NetworkChanged;
use crate::tls::TlsIdentity;
use bytes::{Bytes, BytesMut};
use lattice_link_contract::{LinkInput, LinkOutput, MAX_DATAGRAM, NodeId, PeerLink};
use lattice_reliable_contract::ReliableError;
use quinn_proto::{ConnectionError, DatagramEvent, Endpoint, TransportErrorCode, VarInt};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::Receiver;
use tokio::sync::oneshot;

mod commands;
mod events;
mod pairing;

const CLOSE_DONE: VarInt = VarInt::from_u32(0);
const CLOSE_REFUSED: VarInt = VarInt::from_u32(1);
const CLOSE_IDENTITY: VarInt = VarInt::from_u32(2);
const SHUTDOWN_WAIT: Duration = Duration::from_secs(1);

/// Sans-IO QUIC owner core. It alone owns the peer link, endpoint and connections.
pub(crate) struct QuicCore<L: PeerLink> {
    pub(crate) link: L,
    endpoint: Endpoint,
    tls: TlsIdentity,
    epoch: Instant,
    commands: Receiver<Command>,
    conns: BTreeMap<ConnKey, ConnState>,
    by_handle: BTreeMap<usize, ConnKey>,
    next_conn: u64,
    vaddrs: BTreeMap<NodeId, SocketAddr>,
    peers: BTreeMap<SocketAddr, NodeId>,
    next_vaddr: u64,
    accepted: VecDeque<ConnKey>,
    acceptors: VecDeque<Reply<ConnTicket>>,
    wanted: BTreeSet<NodeId>,
    redial: BTreeMap<NodeId, Duration>,
    /// Connects waiting for a peer's re-dialed connection (RL-27).
    redial_waiters: BTreeMap<NodeId, Vec<Reply<ConnTicket>>>,
    /// Peers observed as pinned, so unpinning closes in-flight dials and
    /// stops re-dialing (RL-7, RL-26) while never-pinned dials still time out
    /// per RL-21.
    pinned_seen: BTreeSet<NodeId>,
    pairing: VecDeque<PairingEvent>,
    /// Peers that answered a pairing proof and have no new connection yet.
    awaiting: BTreeSet<NodeId>,
    shutdown: bool,
    shutdown_started: Option<Duration>,
    shutdown_waiters: Vec<oneshot::Sender<()>>,
    network_changed: NetworkChanged,
    link_errors: u64,
    buf: Vec<u8>,
}

impl<L: PeerLink> std::fmt::Debug for QuicCore<L> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuicCore")
            .field("local", &self.link.local_id())
            .field("connections", &self.conns.len())
            .finish_non_exhaustive()
    }
}

impl<L: PeerLink> QuicCore<L> {
    pub(crate) fn new(
        link: L,
        identity: QuicIdentity,
        epoch: Instant,
        commands: Receiver<Command>,
        network_changed: NetworkChanged,
    ) -> Result<Self, ReliableError> {
        let endpoint_config = endpoint_config(&identity)?;
        let tls = TlsIdentity::new(identity);
        let server = tls.server_config()?;
        Ok(Self {
            link,
            endpoint: Endpoint::new(
                std::sync::Arc::new(endpoint_config),
                Some(std::sync::Arc::new(server)),
                false,
                None,
            ),
            tls,
            epoch,
            commands,
            conns: BTreeMap::new(),
            by_handle: BTreeMap::new(),
            next_conn: 0,
            vaddrs: BTreeMap::new(),
            peers: BTreeMap::new(),
            next_vaddr: 0,
            accepted: VecDeque::new(),
            acceptors: VecDeque::new(),
            wanted: BTreeSet::new(),
            redial: BTreeMap::new(),
            redial_waiters: BTreeMap::new(),
            pinned_seen: BTreeSet::new(),
            pairing: VecDeque::new(),
            awaiting: BTreeSet::new(),
            shutdown: false,
            shutdown_started: None,
            shutdown_waiters: Vec::new(),
            network_changed,
            link_errors: 0,
            buf: Vec::new(),
        })
    }

    fn at(&self, now: Duration) -> Instant {
        self.epoch.checked_add(now).unwrap_or(self.epoch)
    }

    fn vaddr(&mut self, peer: NodeId) -> SocketAddr {
        if let Some(addr) = self.vaddrs.get(&peer) {
            return *addr;
        }
        self.next_vaddr = self.next_vaddr.wrapping_add(1);
        let n = self.next_vaddr;
        let ip = Ipv6Addr::new(
            0xfd00,
            0,
            0,
            0,
            (n >> 48) as u16,
            (n >> 32) as u16,
            (n >> 16) as u16,
            n as u16,
        );
        let addr = SocketAddr::new(IpAddr::V6(ip), 4433);
        self.vaddrs.insert(peer, addr);
        self.peers.insert(addr, peer);
        addr
    }

    fn insert(
        &mut self,
        handle: quinn_proto::ConnectionHandle,
        conn: quinn_proto::Connection,
        attributed: NodeId,
        dialed: bool,
        born: Instant,
    ) -> ConnKey {
        self.next_conn = self.next_conn.saturating_add(1);
        let key = ConnKey(self.next_conn);
        self.by_handle.insert(handle.0, key);
        self.conns.insert(
            key,
            ConnState::new(key, handle, conn, attributed, dialed, born),
        );
        key
    }

    pub(crate) fn handle_link_input(&mut self, now: Duration, input: LinkInput) {
        self.link.handle(now, input);
        self.pump(now);
    }

    /// Processes commands, link outputs, timers, events and outbound datagrams once.
    pub(crate) fn drive(&mut self, now: Duration) {
        self.pump(now);
    }

    /// Earliest monotonic deadline needed by QUIC or the peer link.
    pub(crate) fn deadline(&mut self) -> Option<Duration> {
        let quic = self
            .conns
            .values_mut()
            .filter_map(|conn| conn.quinn.as_mut().and_then(|(_, q)| q.poll_timeout()))
            .map(|instant| instant.saturating_duration_since(self.epoch))
            .min();
        let redial = self.redial.values().copied().min();
        let shutdown = if self.shutdown && !self.shutdown_waiters.is_empty() {
            self.shutdown_started
                .map(|started| started.saturating_add(SHUTDOWN_WAIT))
        } else {
            None
        };
        let handshake = self
            .conns
            .values()
            .filter(|conn| !conn.established && conn.lost.is_none())
            .map(|conn| {
                conn.born
                    .checked_add(HANDSHAKE_TIMEOUT)
                    .unwrap_or(conn.born)
                    .saturating_duration_since(self.epoch)
            })
            .min();
        [quic, redial, shutdown, handshake, self.link.deadline()]
            .into_iter()
            .flatten()
            .min()
    }

    fn pump(&mut self, now: Duration) {
        // Network-change notifications are coalesced into one atomic flag so a
        // storm of them can neither fill the bounded command channel nor be lost:
        // a set flag is always observed by the next pump, and applying
        // `LinkInput::NetworkChanged` more than once is harmless.
        if self.network_changed.take() {
            self.link.handle(now, LinkInput::NetworkChanged);
        }
        self.sync_pins(now);
        self.process_commands(now);
        self.pump_link_outputs(now);
        self.process_timers(now);
        self.process_redials(now);
        self.pump_connections(now);
        self.pump_transmits(now);
        self.finish_shutdown(now);
    }

    fn process_commands(&mut self, now: Duration) {
        while let Ok(command) = self.commands.try_recv() {
            self.command(now, command);
        }
    }

    fn pump_link_outputs(&mut self, now: Duration) {
        while let Some(output) = self.link.poll_output() {
            match output {
                LinkOutput::Datagram { peer, bytes } => self.datagram(now, peer, bytes),
                LinkOutput::Paired { peer, name } => {
                    self.push_pairing(PairingEvent::Accepted { peer, name });
                }
                LinkOutput::Proved { peer } => self.reconnect_proved(now, peer),
                LinkOutput::Status { .. } => {}
                LinkOutput::Error { .. } => {
                    self.link_errors = self.link_errors.saturating_add(1);
                }
            }
        }
    }

    pub(crate) const fn link_error_count(&self) -> u64 {
        self.link_errors
    }

    fn datagram(&mut self, now: Duration, peer: NodeId, bytes: Bytes) {
        if bytes.is_empty() || bytes.len() > MAX_DATAGRAM || bytes[0] & 0x40 == 0 {
            return;
        }
        let remote = self.vaddr(peer);
        let at = self.at(now);
        self.buf.clear();
        match self.endpoint.handle(
            at,
            remote,
            None,
            None,
            BytesMut::from(bytes.as_ref()),
            &mut self.buf,
        ) {
            Some(DatagramEvent::ConnectionEvent(handle, event)) => {
                let key = self.by_handle.get(&handle.0).copied();
                if let Some(conn) = key
                    .and_then(|key| self.conns.get_mut(&key))
                    .and_then(|state| state.quinn.as_mut())
                {
                    conn.1.handle_event(event);
                }
            }
            Some(DatagramEvent::NewConnection(incoming)) => self.incoming(now, incoming),
            Some(DatagramEvent::Response(transmit)) => {
                self.respond(now, transmit.destination, transmit.size);
            }
            None => {}
        }
    }

    /// Counts live half-open/established connection states attributed to `peer`.
    fn live_conns_of(&self, peer: NodeId) -> usize {
        self.conns
            .values()
            .filter(|state| state.attributed == peer && state.lost.is_none())
            .count()
    }

    /// Hardening caps for inbound handshakes: a bounded number of connection
    /// states endpoint-wide, plus a per-peer cap which still leaves room for
    /// the one-outbound/one-inbound pair of simultaneous dial.
    fn inbound_over_capacity(&self, peer: NodeId) -> bool {
        self.conns.len() >= MAX_CONNECTION_STATES
            || self.live_conns_of(peer) >= MAX_LIVE_CONNS_PER_PEER
    }

    fn incoming(&mut self, now: Duration, incoming: quinn_proto::Incoming) {
        let at = self.at(now);
        let attributed = self.peers.get(&incoming.remote_address()).copied();
        self.buf.clear();
        // An over-capacity endpoint silently drops the Initial: a refusal per
        // Initial would be unbounded outbound amplification under a flood.
        if self.shutdown || attributed.is_none() {
            let transmit = self.endpoint.refuse(incoming, &mut self.buf);
            self.respond(now, transmit.destination, transmit.size);
            return;
        }
        if attributed.is_some_and(|peer| self.inbound_over_capacity(peer)) {
            return;
        }
        if attributed.is_some_and(|peer| !self.link.is_pinned(peer)) {
            let transmit = self.endpoint.refuse(incoming, &mut self.buf);
            self.respond(now, transmit.destination, transmit.size);
            return;
        }
        if let Some(peer) = attributed {
            self.pinned_seen.insert(peer);
        }
        match self.endpoint.accept(incoming, at, &mut self.buf, None) {
            Ok((handle, conn)) => {
                if let Some(peer) = attributed {
                    self.insert(handle, conn, peer, false, at);
                }
            }
            Err(error) => {
                if let Some(transmit) = error.response {
                    self.respond(now, transmit.destination, transmit.size);
                }
            }
        }
    }

    fn respond(&mut self, now: Duration, to: SocketAddr, size: usize) {
        let Some(peer) = self.peers.get(&to).copied() else {
            return;
        };
        let Some(bytes) = self.buf.get(..size) else {
            return;
        };
        let bytes = bytes.to_vec();
        self.send_quic_datagram(now, peer, &bytes);
    }

    fn send_quic_datagram(&mut self, now: Duration, peer: NodeId, bytes: &[u8]) {
        if bytes.first().is_some_and(|first| first & 0x40 != 0) && bytes.len() <= MAX_DATAGRAM {
            self.link.send(now, peer, bytes);
        }
    }
}

fn map_connection_error(reason: &ConnectionError, dialing: bool) -> ReliableError {
    match reason {
        ConnectionError::TransportError(error) if dialing && is_crypto_error(error.code) => {
            ReliableError::Auth
        }
        ConnectionError::TransportError(_) if dialing => ReliableError::Unreachable,
        ConnectionError::VersionMismatch if dialing => ReliableError::Unreachable,
        ConnectionError::TimedOut if dialing => ReliableError::Unreachable,
        ConnectionError::Reset if dialing => ReliableError::Unreachable,
        ConnectionError::ApplicationClosed(close)
            if close.error_code == CLOSE_REFUSED && dialing =>
        {
            ReliableError::Unreachable
        }
        ConnectionError::ApplicationClosed(close) if close.error_code == CLOSE_REFUSED => {
            ReliableError::Refused
        }
        ConnectionError::ApplicationClosed(close) if close.error_code == CLOSE_IDENTITY => {
            ReliableError::Auth
        }
        _ => ReliableError::Closed,
    }
}

fn is_crypto_error(code: TransportErrorCode) -> bool {
    (0x100..0x200).contains(&u64::from(code))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::MAX_CONNECTION_STATES;
    use ed25519_dalek::{Signer as _, SigningKey};
    use lattice_link_contract::{Chain, LinkError, PathKind, PeerState};

    #[derive(Debug)]
    struct StubLink {
        node: NodeId,
        unpinned: BTreeSet<NodeId>,
        sent: Vec<(NodeId, Vec<u8>)>,
        inputs: Vec<LinkInput>,
        outputs: std::collections::VecDeque<LinkOutput>,
    }

    impl PeerLink for StubLink {
        fn local_id(&self) -> NodeId {
            self.node
        }
        fn pin(&mut self, _: Duration, peer: NodeId) -> Result<(), LinkError> {
            self.unpinned.remove(&peer);
            Ok(())
        }
        fn unpin(&mut self, _: Duration, peer: NodeId) {
            self.unpinned.insert(peer);
        }
        fn is_pinned(&self, peer: NodeId) -> bool {
            !self.unpinned.contains(&peer)
        }
        fn add_chains(&mut self, _: Duration, _: NodeId, _: &[Chain]) -> Result<(), LinkError> {
            Ok(())
        }
        fn remove_peer(&mut self, _: Duration, _: NodeId) {}
        fn send(&mut self, _: Duration, peer: NodeId, bytes: &[u8]) {
            self.sent.push((peer, bytes.to_vec()));
        }
        fn path(&self, _: NodeId) -> Option<PathKind> {
            None
        }
        fn state(&self, _: NodeId) -> Option<PeerState> {
            None
        }
        fn rtt(&self, _: NodeId) -> Option<Duration> {
            None
        }
        fn handle(&mut self, _: Duration, input: LinkInput) {
            self.inputs.push(input);
        }
        fn poll_output(&mut self) -> Option<LinkOutput> {
            self.outputs.pop_front()
        }
        fn deadline(&self) -> Option<Duration> {
            None
        }
    }

    fn identity(seed: u8) -> (QuicIdentity, NodeId) {
        let key = SigningKey::from_bytes(&[seed; 32]);
        let node = NodeId::from_bytes(key.verifying_key().to_bytes());
        (
            QuicIdentity::new(
                node,
                std::sync::Arc::new(move |msg| key.sign(msg).to_bytes()),
            ),
            node,
        )
    }

    fn core(seed: u8) -> QuicCore<StubLink> {
        let (id, node) = identity(seed);
        let (_tx, rx) = tokio::sync::mpsc::channel(1);
        let link = StubLink {
            node,
            unpinned: BTreeSet::new(),
            sent: Vec::new(),
            inputs: Vec::new(),
            outputs: std::collections::VecDeque::new(),
        };
        QuicCore::new(link, id, Instant::now(), rx, NetworkChanged::new()).expect("test core")
    }

    /// A real client Initial of `attacker` dialing `victim`, captured sans-IO.
    fn initial_bytes(attacker: &mut QuicCore<StubLink>, victim: NodeId, now: Duration) -> Bytes {
        attacker.start_connect(victim, now).expect("attacker dial");
        attacker.pump_transmits(now);
        let (_, bytes) = attacker
            .link
            .sent
            .first()
            .expect("attacker initial transmit");
        Bytes::copy_from_slice(bytes)
    }

    #[test]
    fn link_error_outputs_are_counted_for_owner_composition() {
        let now = Duration::ZERO;
        let mut core = core(1);
        core.link.outputs.push_back(LinkOutput::Error {
            error: LinkError::Io,
        });
        core.link.outputs.push_back(LinkOutput::Error {
            error: LinkError::Io,
        });
        core.drive(now);
        assert_eq!(core.link_error_count(), 2, "case=both_errors_counted");
    }

    #[test]
    fn inbound_initial_below_caps_is_accepted() {
        let now = Duration::ZERO;
        let mut victim = core(1);
        let victim_node = victim.link.local_id();
        let mut attacker = core(2);
        let attacker_node = attacker.link.local_id();
        let initial = initial_bytes(&mut attacker, victim_node, now);
        victim.datagram(now, attacker_node, initial);
        assert_eq!(victim.conns.len(), 1, "case=accepted");
    }

    #[test]
    fn inbound_initial_at_per_peer_cap_is_silently_dropped() {
        let now = Duration::ZERO;
        let mut victim = core(1);
        let victim_node = victim.link.local_id();
        let mut attacker = core(2);
        let attacker_node = attacker.link.local_id();
        // Two live states already attributed to the peer: the simultaneous-dial
        // pair of one outbound plus one inbound. A third handshake must be dropped.
        victim.start_connect(attacker_node, now).expect("dial");
        victim.start_connect(attacker_node, now).expect("dial");
        let before = victim.conns.len();
        victim.link.sent.clear();
        let initial = initial_bytes(&mut attacker, victim_node, now);
        victim.datagram(now, attacker_node, initial);
        assert_eq!(victim.conns.len(), before, "case=no_new_state");
        assert!(victim.link.sent.is_empty(), "case=silent_drop");
    }

    #[test]
    fn inbound_initial_below_per_peer_cap_is_still_accepted() {
        let now = Duration::ZERO;
        let mut victim = core(1);
        let victim_node = victim.link.local_id();
        let mut attacker = core(2);
        let attacker_node = attacker.link.local_id();
        // One live state leaves room for the second simultaneous-dial handshake.
        victim.start_connect(attacker_node, now).expect("dial");
        let before = victim.conns.len();
        let initial = initial_bytes(&mut attacker, victim_node, now);
        victim.datagram(now, attacker_node, initial);
        assert_eq!(victim.conns.len(), before + 1, "case=second_accepted");
    }

    #[test]
    fn inbound_initial_at_global_cap_is_silently_dropped() {
        let now = Duration::ZERO;
        let mut victim = core(1);
        let victim_node = victim.link.local_id();
        let mut attacker = core(2);
        let attacker_node = attacker.link.local_id();
        for seed in 100..100u8 + MAX_CONNECTION_STATES as u8 {
            let (_id, node) = identity(seed);
            victim.start_connect(node, now).expect("dial");
        }
        assert_eq!(victim.conns.len(), MAX_CONNECTION_STATES, "case=full");
        victim.link.sent.clear();
        let initial = initial_bytes(&mut attacker, victim_node, now);
        victim.datagram(now, attacker_node, initial);
        assert_eq!(victim.conns.len(), MAX_CONNECTION_STATES, "case=no_growth");
        assert!(victim.link.sent.is_empty(), "case=silent_drop");
    }

    #[test]
    fn pending_network_changed_is_drained_exactly_once_per_pump() {
        let now = Duration::ZERO;
        let mut victim = core(1);
        victim.network_changed.set();
        victim.network_changed.set();
        victim.drive(now);
        let count = victim
            .link
            .inputs
            .iter()
            .filter(|input| **input == LinkInput::NetworkChanged)
            .count();
        assert_eq!(count, 1, "case=coalesced");
        victim.network_changed.set();
        victim.drive(now);
        let count = victim
            .link
            .inputs
            .iter()
            .filter(|input| **input == LinkInput::NetworkChanged)
            .count();
        assert_eq!(count, 2, "case=never_lost");
    }

    fn redial_waiting(core: &QuicCore<StubLink>) -> usize {
        core.redial_waiters.values().map(Vec::len).sum()
    }

    // A connect cancelled while it waits for a re-dial is forgotten, so a
    // dead peer never accumulates cancelled connects.
    #[test]
    fn cancelled_redial_waiters_are_pruned_on_push_and_tick() {
        let now = Duration::ZERO;
        let mut core = core(1);
        let (_id, peer) = identity(2);
        core.wanted.insert(peer);
        for _ in 0..8 {
            let (reply, receiver) = tokio::sync::oneshot::channel();
            core.connect_command(now, peer, reply);
            drop(receiver);
        }
        assert_eq!(redial_waiting(&core), 1, "case=pruned_on_push");
        core.drive(now);
        assert_eq!(redial_waiting(&core), 0, "case=pruned_on_tick");
    }

    #[test]
    fn crypto_transport_errors_map_to_auth_only_while_dialing() {
        let error = ConnectionError::TransportError(quinn_proto::TransportError {
            code: TransportErrorCode::crypto(0x31),
            frame: None,
            reason: "bad key".into(),
        });
        assert_eq!(
            map_connection_error(&error, true),
            ReliableError::Auth,
            "case=dialing"
        );
        assert_eq!(
            map_connection_error(&error, false),
            ReliableError::Closed,
            "case=established"
        );
        assert_eq!(
            map_connection_error(&ConnectionError::TimedOut, true),
            ReliableError::Unreachable,
            "case=timeout"
        );
        let refused = ConnectionError::ApplicationClosed(quinn_proto::ApplicationClose {
            error_code: CLOSE_REFUSED,
            reason: b"refused".as_slice().into(),
        });
        assert_eq!(
            map_connection_error(&refused, true),
            ReliableError::Unreachable,
            "case=establishment_refused_is_unreachable"
        );
        assert_eq!(
            map_connection_error(&refused, false),
            ReliableError::Refused,
            "case=operational_refused"
        );
    }
}
