//! The sans-IO `Node`: all network state of one node, driven by one owner (D56;
//! 12-node.md).
//!
//! `Node::handle(now, wall, input) -> outputs`, `Node::poll_transmit(now)` and
//! `Node::deadline()` take `&mut self` and have one caller: the owner loop
//! ([`crate::owner`]) or a test harness. No tokio, no socket, no clock: `now` is a
//! `Duration` since the node's epoch, taken once at creation (rule 3).
//!
//! Direct UDP only until M2.14(c), which adds `NetCore` (routes, relay registrations) as a
//! field of `Node` and routes each pulled transmit through it (rule 10).

use crate::tls::Identity;
use bytes::BytesMut;
use lattice_key::{NodeId, NodeKey};
use lattice_transport::TransportError;
use quinn_proto::{DatagramEvent, Endpoint, Incoming};
use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::ops::Bound;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

pub(crate) mod cmd;
mod conn;
mod events;
mod ops;
mod pull;
mod seed;

pub(crate) use cmd::{CLOSE_GENERIC, CLOSE_REFUSED};
pub(crate) use cmd::{
    CallId, Cmd, ConnKey, Input, NewConn, NewStream, Origin, Output, Signal, Value,
};
pub(crate) use pull::Pull;
pub(crate) use seed::Seeds;

#[cfg(test)]
mod harness;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_lifecycle;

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
}

impl Node {
    /// A node with `key`, its clock starting at `epoch`. `seeds` fixes every random
    /// source `Node` controls (rule 24); `None` seeds from OS entropy.
    ///
    /// # Errors
    ///
    /// [`TransportError::Io`] when the TLS config cannot be built.
    pub(crate) fn new(
        key: Arc<NodeKey>,
        epoch: Instant,
        seeds: Option<Seeds>,
    ) -> Result<Self, TransportError> {
        let cfg = seed::endpoint_config(&key, seeds);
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
        })
    }

    /// Each connection's live handle count (rule 20).
    #[cfg(test)]
    pub(crate) fn handle_counts(&self) -> Vec<u32> {
        self.conns.values().map(|c| c.handles).collect()
    }

    /// The instant `now = 0` stands for.
    pub(crate) fn epoch(&self) -> Instant {
        self.epoch
    }

    fn at(&self, now: Duration) -> Instant {
        self.epoch.checked_add(now).unwrap_or(self.epoch)
    }

    /// Feeds one input; returns what the owner must do (rule 1).
    ///
    /// `wall` is for `NetCore`'s registrations (M2.14(c)); direct mode does not read it.
    pub(crate) fn handle(&mut self, now: Duration, _wall: SystemTime, input: Input) -> Vec<Output> {
        let at = self.at(now);
        match input {
            Input::Datagram { from, bytes } => self.datagram(at, from, bytes),
            Input::Command { id, cmd } => self.command(at, id, cmd),
            Input::Unclaimed { id, value } => self.unclaimed(at, id, value),
            Input::Signal(signal) => self.signal(at, signal),
            Input::Timer => self.timer(at),
            Input::NetworkChanged => tracing::debug!("network changed: NetCore lands in M2.14(c)"),
            Input::SendFailed { to, kind } => {
                // Loss for quinn-proto: it retransmits (rule 7, FR1).
                tracing::debug!(%to, ?kind, "send failed: treated as loss");
            }
        }
        self.pump(at);
        self.check_drain(at);
        std::mem::take(&mut self.out)
    }

    /// The next datagram to send (rule 5): endpoint answers first, then each connection in
    /// turn.
    pub(crate) fn poll_transmit(&mut self, now: Duration) -> Option<Transmit> {
        if let Some(t) = self.responses.pop_front() {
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

    fn transmit_of(&mut self, key: ConnKey, at: Instant) -> Option<Transmit> {
        let c = self.conns.get_mut(&key)?;
        let (_, conn) = c.quinn.as_mut()?;
        self.buf.clear();
        let t = conn.poll_transmit(at, 1, &mut self.buf)?;
        let bytes = self.buf.get(..t.size).map(<[u8]>::to_vec)?;
        self.endpoint_events(key);
        Some(Transmit {
            to: t.destination,
            bytes,
        })
    }

    /// The earliest instant `Node` needs a `Timer` (rule 4), as a `Duration` since the epoch.
    pub(crate) fn deadline(&mut self) -> Option<Duration> {
        let conns = self
            .conns
            .values_mut()
            .filter_map(|c| c.quinn.as_mut().and_then(|(_, q)| q.poll_timeout()));
        let drain = self.drain.as_ref().map(|d| d.until);
        let next = conns.chain(drain).min()?;
        Some(next.saturating_duration_since(self.epoch))
    }

    fn timer(&mut self, at: Instant) {
        for c in self.conns.values_mut() {
            if let Some((_, q)) = &mut c.quinn
                && q.poll_timeout().is_some_and(|t| t <= at)
            {
                q.handle_timeout(at);
            }
        }
    }

    fn datagram(&mut self, at: Instant, from: SocketAddr, bytes: BytesMut) {
        self.buf.clear();
        match self
            .endpoint
            .handle(at, from, None, None, bytes, &mut self.buf)
        {
            Some(DatagramEvent::ConnectionEvent(ch, ev)) => {
                let key = self.by_handle.get(&ch.0).copied();
                if let Some((_, q)) = key
                    .and_then(|k| self.conns.get_mut(&k))
                    .and_then(|c| c.quinn.as_mut())
                {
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
        self.by_handle.insert(ch.0, key);
        self.conns.insert(key, conn::ConnState::new(key, ch, conn));
        key
    }
}
