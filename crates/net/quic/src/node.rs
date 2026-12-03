//! The sans-IO `Node`: all network state of one node, driven by one owner (D56;
//! 12-node.md).
//!
//! `Node::handle(now, wall, input) -> outputs`, `Node::poll_transmit(now)` and
//! `Node::deadline()` take `&mut self` and have one caller: the owner loop or a test
//! harness. No tokio, no socket, no clock: `now` is a `Duration` since the node's epoch,
//! taken once at creation (rule 3).
//!
//! `LinkCore` (registrations, sessions, pings) is a field of `Node`: every datagram read
//! goes through it, QUIC comes back from a link peer's `PeerAddr`, and every QUIC datagram
//! and endpoint answer to a `PeerAddr` goes out through `LinkCore::send` (15-link.md,
//! rules 15–19). One UDP socket carries everything (rule 8).

use crate::msg::{CallId, Cmd, ConnKey, NewConn, Signal, Value};
use crate::tls::Identity;
use bytes::BytesMut;
use lattice_key::{NodeId, NodeKey};
use lattice_link::{HomeRelay, LinkCore, PeerAddr, RelayStatus};
use lattice_transport::{CloseReason, TransportError};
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
mod route;
mod seed;

pub(crate) use input::{CLOSE_IDENTITY, CLOSE_REFUSED, Input, Output};
pub(crate) use pull::Pull;
pub(crate) use seed::Seeds;

#[cfg(test)]
mod harness;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_direct;
#[cfg(test)]
mod tests_inbound;
#[cfg(test)]
mod tests_lifecycle;
#[cfg(test)]
mod tests_link;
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

/// Inbound connections one link peer may hold in their handshake or waiting for `accept`
/// (12-node.md, rule 25; proposed). More Initials from it are refused.
pub(crate) const INBOUND_PER_PEER: usize = 4;

/// Inbound connections all link peers may hold in their handshake or waiting for `accept`
/// (12-node.md, rule 25; proposed).
pub(crate) const INBOUND_MAX: usize = 64;

/// The share of [`INBOUND_MAX`] only trusted link peers may use (12-node.md, rule 25;
/// proposed).
pub(crate) const INBOUND_TRUSTED: usize = 16;

/// The longest an inbound connection may stay in its handshake (12-node.md, rule 25;
/// proposed).
pub(crate) const HANDSHAKE_DEADLINE: Duration = Duration::from_secs(10);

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
    /// The one connection per peer (D4).
    reuse: BTreeMap<NodeId, ConnKey>,
    /// Established inbound connections no `accept` took yet.
    accepted: VecDeque<ConnKey>,
    acceptors: VecDeque<CallId>,
    /// Datagrams the endpoint answered itself (version negotiation, reset, refusal),
    /// wrapped by the link for their peer (15-link.md, rule 17).
    responses: VecDeque<Transmit>,
    transport_alive: bool,
    drain: Option<Drain>,
    exited: bool,
    /// Round-robin position of `poll_transmit`.
    cursor: ConnKey,
    buf: Vec<u8>,
    out: Vec<Output>,
    /// The link (15-link.md): sessions, registrations, pings, relay statuses.
    link: LinkCore,
    /// `LinkCore` calls waiting for their answer: `LinkHandle` requests.
    link_calls: BTreeMap<lattice_link::CallId, CallId>,
    /// `connect`s waiting for the peer's session (15-link.md, rule 19).
    sessions: BTreeMap<lattice_link::CallId, (CallId, NodeId)>,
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
        let cfg = seed::endpoint_config(&key, seeds)?;
        let link = match seeds {
            Some(s) => LinkCore::with_seed(key.clone(), home, s.link),
            None => LinkCore::with_os(key.clone(), home, crate::tls::fill_random),
        }
        .map_err(|e| TransportError::Io(e.code().to_owned()))?;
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
            link,
            link_calls: BTreeMap::new(),
            sessions: BTreeMap::new(),
            wall_ms: 0,
        })
    }

    /// Every relay registration's status, the home relay first.
    /// The socket's LAN addresses, the link's candidates (13-path-control.md, rule 26).
    pub(crate) fn set_lan(&mut self, addrs: Vec<std::net::SocketAddr>) {
        self.link.set_lan(addrs);
    }

    /// Direct paths on or off (13-path-control.md, rule 37).
    pub(crate) fn set_direct(&mut self, at: Instant, direct: lattice_link::Direct) {
        self.link
            .set_direct(at.saturating_duration_since(self.epoch), direct);
    }

    pub(crate) fn relay_statuses(&self) -> Vec<RelayStatus> {
        self.link.relay_statuses()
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
            Input::NetworkChanged => self.link_input(at, lattice_link::Input::NetworkChanged),
            // Loss for quinn-proto: it retransmits (rule 7, FR1).
            Input::SendFailed { to, kind } => self.send_failed(at, to, kind),
        }
        self.pump(at);
        self.link_outputs(at);
        self.check_drain(at);
        std::mem::take(&mut self.out)
    }

    /// The next datagram to send (rule 5): endpoint answers first, then the link's own
    /// (handshakes, registrations, records, a QUIC datagram held behind its `CONFIRM`),
    /// then each connection in turn.
    pub(crate) fn poll_transmit(&mut self, now: Duration) -> Option<Transmit> {
        if let Some(t) = self.responses.pop_front() {
            return Some(t);
        }
        if let Some(t) = self.link.poll_transmit(now) {
            return Some(Transmit {
                to: t.to(),
                bytes: t.bytes().to_vec(),
            });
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

    /// The earliest instant `Node` needs a `Timer` (rule 4), as a `Duration` since the epoch.
    pub(crate) fn deadline(&mut self) -> Option<Duration> {
        let handshakes = self
            .conns
            .values()
            .filter_map(|c| c.handshake_deadline(HANDSHAKE_DEADLINE))
            .min();
        let conns = self
            .conns
            .values_mut()
            .filter_map(|c| c.quinn.as_mut().and_then(|(_, q)| q.poll_timeout()));
        let drain = self.drain.as_ref().map(|d| d.until);
        let quinn = conns.chain(drain).chain(handshakes).min();
        let quinn = quinn.map(|t| t.saturating_duration_since(self.epoch));
        quinn.into_iter().chain(self.link.deadline()).min()
    }

    fn timer(&mut self, at: Instant) {
        for c in self.conns.values_mut() {
            if c.handshake_deadline(HANDSHAKE_DEADLINE)
                .is_some_and(|t| t <= at)
            {
                tracing::debug!("inbound handshake past its deadline: closed");
                c.close(at, CloseReason::Refused, &mut self.out);
            }
            if let Some((_, q)) = &mut c.quinn
                && q.poll_timeout().is_some_and(|t| t <= at)
            {
                q.handle_timeout(at);
            }
        }
        let now = at.saturating_duration_since(self.epoch);
        if self.link.deadline().is_some_and(|d| d <= now) {
            self.link_input(at, lattice_link::Input::Timer);
        }
    }

    /// A QUIC datagram the link delivered from `peer` (15-link.md, rule 16).
    fn quic(&mut self, at: Instant, peer: PeerAddr, bytes: BytesMut) {
        self.buf.clear();
        match self
            .endpoint
            .handle(at, peer.addr(), None, None, bytes, &mut self.buf)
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
            Some(DatagramEvent::Response(t)) => self.respond(at, t.destination, t.size),
            None => {}
        }
    }

    /// An endpoint answer to `to`, a `PeerAddr`: the link wraps it for that peer's current
    /// path; one to a removed peer is dropped (15-link.md, rule 17).
    fn respond(&mut self, at: Instant, to: SocketAddr, size: usize) {
        let now = at.saturating_duration_since(self.epoch);
        let (Some(peer), Some(bytes)) = (PeerAddr::of(to), self.buf.get(..size)) else {
            return;
        };
        let Some(t) = self.link.send(now, peer, bytes) else {
            return;
        };
        if self.responses.len() >= RESPONSES_MAX {
            // Like a full socket buffer: the oldest answer is lost; its sender retries.
            self.responses.pop_front();
        }
        self.responses.push_back(Transmit {
            to: t.to(),
            bytes: t.bytes().to_vec(),
        });
    }

    /// An Initial from a link peer opens an inbound connection, unless the node drains
    /// (15-link.md, rule 16) or the inbound caps are reached (rule 25).
    fn incoming(&mut self, at: Instant, incoming: Incoming) {
        self.buf.clear();
        let full = self.inbound_full(PeerAddr::of(incoming.remote_address()));
        if full || self.drain.is_some() || !self.transport_alive {
            if full {
                tracing::debug!("inbound cap reached: refused");
            }
            let t = self.endpoint.refuse(incoming, &mut self.buf);
            self.respond(at, t.destination, t.size);
            return;
        }
        match self.endpoint.accept(incoming, at, &mut self.buf, None) {
            Ok((ch, conn)) => {
                self.insert(at, ch, conn);
            }
            Err(e) => {
                tracing::debug!(cause = %e.cause, "inbound connection refused");
                if let Some(t) = e.response {
                    self.respond(at, t.destination, t.size);
                }
            }
        }
    }

    /// Whether a new inbound connection from `peer` would pass [`INBOUND_PER_PEER`] or
    /// [`INBOUND_MAX`], or, untrusted, the share below [`INBOUND_TRUSTED`]: those in their
    /// handshake or waiting for `accept` count (rule 25).
    fn inbound_full(&self, peer: Option<PeerAddr>) -> bool {
        let pending = self.conns.values().filter(|c| {
            !c.dialed
                && c.lost.is_none()
                && c.quinn.is_some()
                && (!c.established || self.accepted.contains(&c.key))
        });
        let trusted = |p: Option<PeerAddr>| p.is_some_and(|p| self.link.trusted(p));
        let (mut all, mut untrusted, mut theirs) = (0usize, 0usize, 0usize);
        for c in pending {
            all = all.saturating_add(1);
            if !trusted(c.peer_addr) {
                untrusted = untrusted.saturating_add(1);
            }
            if c.peer_addr == peer {
                theirs = theirs.saturating_add(1);
            }
        }
        let shared = INBOUND_MAX.saturating_sub(INBOUND_TRUSTED);
        all >= INBOUND_MAX || theirs >= INBOUND_PER_PEER || (!trusted(peer) && untrusted >= shared)
    }

    /// A new connection, dialed or inbound. The link holds its peer from now until
    /// quinn-proto drained it, so its `PeerAddr` names no other node meanwhile
    /// (16-link-handshake.md, rule 33).
    fn insert(
        &mut self,
        at: Instant,
        ch: quinn_proto::ConnectionHandle,
        conn: quinn_proto::Connection,
    ) -> ConnKey {
        self.next_key = self.next_key.saturating_add(1);
        let key = ConnKey(self.next_key);
        let peer = PeerAddr::of(conn.remote_address());
        self.by_handle.insert(ch.0, key);
        let mut state = conn::ConnState::new(key, ch, conn, peer, at);
        if let Some(p) = peer {
            self.link.hold(at.saturating_duration_since(self.epoch), p);
            state.linked = true;
        }
        self.conns.insert(key, state);
        key
    }
}
