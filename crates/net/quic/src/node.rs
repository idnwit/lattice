//! The sans-IO `Node`: all network state of one node, driven by one owner (D56;
//! 12-node.md).
//!
//! `Node::handle(now, wall, input) -> outputs`, `Node::poll_transmit(now)` and
//! `Node::deadline()` take `&mut self` and have one caller: the owner loop or a test
//! harness. No tokio, no socket, no clock: `now` is a `Duration` since the node's epoch,
//! taken once at creation (rule 3).
//!
//! `NetCore` (routes, relay registrations) is a field of `Node`; each pulled transmit to a
//! virtual address goes through it (rule 10). One UDP socket carries relay and direct
//! traffic and both legs of the dial race (rule 8).

use crate::msg::{CallId, Cmd, ConnKey, NewConn, Signal, Value};
use crate::tls::Identity;
use bytes::BytesMut;
use lattice_key::{NodeId, NodeKey};
use lattice_link::{Entropy, Event, LinkCore, NetCore, Nonces, VirtualAddrs};
use lattice_link::{HomeRelay, RelayStatus};
use lattice_transport::{PathKind, TransportError};
use quinn_proto::{DatagramEvent, Endpoint, Incoming};
use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::ops::Bound;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod conn;
mod events;
mod input;
mod ops;
mod pull;
mod relay;
mod route;
mod seed;

pub(crate) use input::{CLOSE_REFUSED, Input, Output};
pub(crate) use pull::Pull;
pub(crate) use seed::Seeds;

#[cfg(test)]
mod harness;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_lifecycle;
#[cfg(test)]
mod tests_read;
#[cfg(test)]
mod tests_relay;
#[cfg(test)]
mod tests_relay_more;
#[cfg(test)]
mod tests_status;

/// Longest wait of a drain for the peers to be told (01-transport.md, Transport trait
/// rule 3; proposed).
pub(crate) const SHUTDOWN_WAIT: Duration = Duration::from_secs(1);

/// Endpoint answers held at most while the socket would block (proposed).
const RESPONSES_MAX: usize = 64;

/// One UDP datagram to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Transmit {
    pub(crate) to: SocketAddr,
    pub(crate) bytes: Vec<u8>,
}

/// A drain in progress: `shutdown()` or the last handle gone (rule 22).
#[derive(Debug)]
struct Drain {
    until: Instant,
    waiters: Vec<CallId>,
}

/// All network state of one node (12-node.md, rule 2).
pub(crate) struct Node {
    epoch: Instant,
    endpoint: Endpoint,
    identity: Identity,
    conns: BTreeMap<ConnKey, conn::ConnState>,
    /// quinn-proto's handle of each live connection.
    by_handle: BTreeMap<usize, ConnKey>,
    next_key: u64,
    /// Where each peer listens (direct mode address book).
    peers: BTreeMap<NodeId, SocketAddr>,
    /// The one connection per peer (D4).
    reuse: BTreeMap<NodeId, ConnKey>,
    /// Established inbound connections no `accept` took yet.
    accepted: VecDeque<ConnKey>,
    acceptors: VecDeque<CallId>,
    /// Datagrams the endpoint answered itself (version negotiation, reset, refusal).
    responses: VecDeque<Transmit>,
    transport_alive: bool,
    drain: Option<Drain>,
    exited: bool,
    /// Round-robin position of `poll_transmit`.
    cursor: ConnKey,
    buf: Vec<u8>,
    out: Vec<Output>,
    /// The connection core: registrations, paths, pings, rounds (10-netcore.md).
    netcore: NetCore,
    /// The link (15-link.md): only `LinkHandle` requests reach it until D64 step 6.
    link: LinkCore,
    /// `LinkCore` calls waiting for their answer.
    link_calls: BTreeMap<lattice_link::CallId, CallId>,
    vaddrs: VirtualAddrs,
    /// `NetCore`'s sends and the relay probes, before any connection's.
    relay_out: VecDeque<Transmit>,
    /// Dials waiting for a relay registration.
    waits: Vec<relay::RegWait>,
    probes: Vec<relay::RelayProbe>,
    /// Peers dialed through their own relay: address and id (D49).
    peer_relays: BTreeMap<NodeId, (SocketAddr, NodeId)>,
    relays_shown: Vec<RelayStatus>,
    /// Direct-only mode accepts QUIC from any address; relay mode only from virtual ones
    /// (01-transport.md, Paths rule 10).
    accept_direct: bool,
    /// The wall clock of the current input, UNIX ms.
    wall_ms: u64,
}

impl Node {
    /// A node with `key`, its clock starting at `epoch`, registered at `home` (none in
    /// direct-only mode). `seeds` fixes every random source `Node` controls (rule 24);
    /// `None` seeds from OS entropy.
    ///
    /// # Errors
    ///
    /// [`TransportError::Io`] when the TLS config cannot be built, or the OS gives no
    /// randomness for the link's boot id.
    pub(crate) fn new(
        key: Arc<NodeKey>,
        epoch: Instant,
        seeds: Option<Seeds>,
        home: Option<HomeRelay>,
    ) -> Result<Self, TransportError> {
        let cfg = seed::endpoint_config(&key, seeds);
        let nonces = seeds.map_or(Nonces::Os(crate::tls::random_nonce), |s| {
            Nonces::seeded(s.nonces)
        });
        let netcore = NetCore::new(key.clone(), home, nonces);
        let entropy = seeds.map_or(Entropy::Os(crate::tls::fill_random), |s| {
            Entropy::Seeded(s.link)
        });
        let link = LinkCore::new(key.clone(), home, entropy)
            .map_err(|e| TransportError::Io(e.code().to_owned()))?;
        let relays_shown = netcore.statuses();
        let identity = Identity::new(key);
        let server = identity.server_config()?;
        // PMTUD off: the UDP payload is fixed (01-transport.md, Paths rule 7).
        let endpoint = Endpoint::new(Arc::new(cfg), Some(Arc::new(server)), false, None);
        Ok(Self {
            epoch,
            endpoint,
            identity,
            conns: BTreeMap::new(),
            by_handle: BTreeMap::new(),
            next_key: 0,
            peers: BTreeMap::new(),
            reuse: BTreeMap::new(),
            accepted: VecDeque::new(),
            acceptors: VecDeque::new(),
            responses: VecDeque::new(),
            transport_alive: true,
            drain: None,
            exited: false,
            cursor: ConnKey(0),
            buf: Vec::new(),
            out: Vec::new(),
            netcore,
            link,
            link_calls: BTreeMap::new(),
            vaddrs: VirtualAddrs::default(),
            relay_out: VecDeque::new(),
            waits: Vec::new(),
            probes: Vec::new(),
            peer_relays: BTreeMap::new(),
            relays_shown,
            accept_direct: home.is_none(),
            wall_ms: 0,
        })
    }

    /// Every relay registration's status, the home relay first.
    pub(crate) fn relay_statuses(&self) -> Vec<RelayStatus> {
        self.relays_shown.clone()
    }

    /// Each connection's live handle count (rule 20).
    #[cfg(test)]
    pub(crate) fn handle_counts(&self) -> Vec<u32> {
        self.conns.values().map(|c| c.handles).collect()
    }

    /// Streams with a live half or queued writes, over every connection (rule 20).
    #[cfg(test)]
    pub(crate) fn open_streams(&self) -> usize {
        self.conns.values().map(conn::ConnState::stream_count).sum()
    }

    /// The instant `now = 0` stands for.
    pub(crate) fn epoch(&self) -> Instant {
        self.epoch
    }

    fn at(&self, now: Duration) -> Instant {
        self.epoch.checked_add(now).unwrap_or(self.epoch)
    }

    /// Feeds one input; returns what the owner must do (rule 1).
    pub(crate) fn handle(&mut self, now: Duration, wall: SystemTime, input: Input) -> Vec<Output> {
        let at = self.at(now);
        self.wall_ms = wall
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        match input {
            Input::Datagram { from, bytes } => self.datagram(at, from, bytes),
            Input::Command { id, cmd } => self.command(at, id, cmd),
            Input::Signal(signal) => self.signal(at, signal),
            Input::Timer => self.timer(at),
            Input::NetworkChanged => {
                self.core(at, Event::NetworkChanged);
            }
            // Loss for quinn-proto: it retransmits (rule 7, FR1).
            Input::SendFailed { to, kind } => self.send_failed(at, to, kind),
        }
        self.pump(at);
        self.check_waits(at);
        self.publish_relays();
        self.check_drain(at);
        std::mem::take(&mut self.out)
    }

    /// The next datagram to send (rule 5): endpoint answers first, then `NetCore`'s sends
    /// and the probes, then each connection in turn.
    pub(crate) fn poll_transmit(&mut self, now: Duration) -> Option<Transmit> {
        if let Some(t) = self.responses.pop_front() {
            return Some(t);
        }
        if let Some(t) = self.relay_out.pop_front() {
            return Some(t);
        }
        let at = self.at(now);
        let after = self
            .conns
            .range((Bound::Excluded(self.cursor), Bound::Unbounded))
            .map(|(k, _)| *k);
        let before = self.conns.range(..=self.cursor).map(|(k, _)| *k);
        let order: Vec<ConnKey> = after.chain(before).collect();
        for key in order {
            if let Some(t) = self.transmit_of(key, at) {
                self.cursor = key;
                return Some(t);
            }
        }
        None
    }

    /// A virtual address, or the address a direct dial of this node went to.
    fn known_source(&self, from: SocketAddr) -> bool {
        self.vaddrs.node_at(from).is_some()
            || self.conns.values().any(|c| {
                c.kind == PathKind::Direct
                    && c.quinn
                        .as_ref()
                        .is_some_and(|(_, q)| q.remote_address() == from)
            })
    }

    /// The earliest instant `Node` needs a `Timer` (rule 4), as a `Duration` since the epoch.
    pub(crate) fn deadline(&mut self) -> Option<Duration> {
        let conns = self
            .conns
            .values_mut()
            .filter_map(|c| c.quinn.as_mut().and_then(|(_, q)| q.poll_timeout()));
        let drain = self.drain.as_ref().map(|d| d.until);
        let quinn = conns.chain(drain).min();
        let quinn = quinn.map(|t| t.saturating_duration_since(self.epoch));
        let core = [self.netcore.deadline(), self.relay_deadline()];
        quinn.into_iter().chain(core.into_iter().flatten()).min()
    }

    fn timer(&mut self, at: Instant) {
        for c in self.conns.values_mut() {
            if let Some((_, q)) = &mut c.quinn
                && q.poll_timeout().is_some_and(|t| t <= at)
            {
                q.handle_timeout(at);
            }
        }
        self.core_tick(at);
        self.drive_probes(at.saturating_duration_since(self.epoch));
    }

    /// A QUIC datagram from `from`: a real address, or a peer's virtual one.
    fn quic(&mut self, at: Instant, from: SocketAddr, bytes: BytesMut) {
        if !self.accept_direct && !self.known_source(from) {
            // Relay mode: QUIC only from a peer's virtual address or a direct dial's
            // address (01-transport.md, Paths rule 10). A raw replay from elsewhere never
            // reaches a connection.
            return;
        }
        self.buf.clear();
        match self
            .endpoint
            .handle(at, from, None, None, bytes, &mut self.buf)
        {
            Some(DatagramEvent::ConnectionEvent(ch, ev)) => {
                let key = self.by_handle.get(&ch.0).copied();
                if let Some(c) = key.and_then(|k| self.conns.get_mut(&k))
                    && let Some((_, q)) = &mut c.quinn
                {
                    c.last_rx = Some(at);
                    q.handle_event(ev);
                }
            }
            Some(DatagramEvent::NewConnection(incoming)) => self.incoming(at, incoming),
            Some(DatagramEvent::Response(t)) => self.respond(t.destination, t.size),
            None => {}
        }
    }

    fn respond(&mut self, to: SocketAddr, size: usize) {
        if self.responses.len() >= RESPONSES_MAX {
            // Like a full socket buffer: the oldest answer is lost; its sender retries.
            self.responses.pop_front();
        }
        if let Some(bytes) = self.buf.get(..size) {
            self.responses.push_back(Transmit {
                to,
                bytes: bytes.to_vec(),
            });
        }
    }

    fn incoming(&mut self, at: Instant, incoming: Incoming) {
        self.buf.clear();
        let virtual_src = self.vaddrs.node_at(incoming.remote_address()).is_some();
        if !self.accept_direct && !virtual_src {
            // Relay mode: direct QUIC needs a validated path (M2.5; Paths rule 10).
            self.endpoint.ignore(incoming);
            return;
        }
        if self.drain.is_some() || !self.transport_alive {
            let t = self.endpoint.refuse(incoming, &mut self.buf);
            self.respond(t.destination, t.size);
            return;
        }
        match self.endpoint.accept(incoming, at, &mut self.buf, None) {
            Ok((ch, conn)) => {
                self.insert(ch, conn);
            }
            Err(e) => {
                tracing::debug!(cause = %e.cause, "inbound connection refused");
                if let Some(t) = e.response {
                    self.respond(t.destination, t.size);
                }
            }
        }
    }

    fn insert(
        &mut self,
        ch: quinn_proto::ConnectionHandle,
        conn: quinn_proto::Connection,
    ) -> ConnKey {
        self.next_key = self.next_key.saturating_add(1);
        let key = ConnKey(self.next_key);
        let kind = match self.vaddrs.node_at(conn.remote_address()) {
            Some(_) => PathKind::Relay,
            None => PathKind::Direct,
        };
        self.by_handle.insert(ch.0, key);
        self.conns
            .insert(key, conn::ConnState::new(key, ch, conn, kind));
        key
    }
}
