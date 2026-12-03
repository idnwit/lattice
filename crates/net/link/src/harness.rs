//! Shared test support (15-link.md › Harness), behind the `harness` feature.
//!
//! [`Pipe`]: a fake datagram pipe between `LinkCore`s, with in-process `RelayEngine`s, a
//! fixed delay, and a filter that drops, rewrites or fails datagrams. Sans-IO: one virtual
//! clock, no sockets, no threads; seeded, so every run is the same.

#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use crate::core::link::{
    CallId, Delivery, Entropy, Input, LinkCall, LinkCore, LinkOutput, PeerAddr,
};
use crate::core::netcore::FailKind;
use crate::core::relay::HomeRelay;
use lattice_key::{NodeId, NodeKey, SecretKeyBytes};
use lattice_relay_proto::{DEFAULT_TTL, EngineOutput, Now, RelayEngine, Token};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

/// The wall clock at virtual time zero, UNIX ms.
const WALL_START: u64 = 1_800_000_000_000;
/// One way across the pipe, unless set otherwise.
const DELAY: Duration = Duration::from_millis(10);
/// The latest a run steps past its last event before it gives up waiting.
const IDLE_STEP: Duration = Duration::from_secs(1);

/// What the filter does with one datagram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fate {
    /// Deliver it as it is.
    Deliver,
    /// Lose it.
    Drop,
    /// Deliver these bytes instead.
    Rewrite(Vec<u8>),
    /// The sender's socket fails it with this kind.
    Fail(FailKind),
}

/// One datagram on the pipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flight {
    /// When it arrives.
    pub at: Duration,
    /// Its source.
    pub from: SocketAddr,
    /// Its destination.
    pub to: SocketAddr,
    /// The datagram.
    pub bytes: Vec<u8>,
}

/// A filter over every datagram sent.
type Filter = Box<dyn FnMut(&Flight) -> Fate>;

struct Node {
    core: LinkCore,
    addr: SocketAddr,
    id: NodeId,
    outputs: Vec<LinkOutput>,
    quic: Vec<(PeerAddr, Vec<u8>)>,
}

struct Relay {
    engine: RelayEngine,
    addr: SocketAddr,
    id: NodeId,
}

/// The fake pipe: nodes, relays, the datagrams in flight and a log of every one sent.
pub struct Pipe {
    nodes: Vec<Node>,
    relays: Vec<Relay>,
    flights: Vec<Flight>,
    log: Vec<Flight>,
    filter: Option<Filter>,
    now: Duration,
    /// Added to every node's wall clock (ms), to step it.
    wall_skew: i64,
    delay: Duration,
    tokens: u64,
    /// Processes started: each draws other randomness.
    boots: u64,
}

impl Default for Pipe {
    fn default() -> Self {
        Self::new()
    }
}

/// The key of `seed`.
pub fn key(seed: u8) -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
}

fn host(net: u8, n: usize, port: u16) -> SocketAddr {
    let n = u8::try_from(n.saturating_add(1)).unwrap_or(u8::MAX);
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, net, n)), port)
}

impl Pipe {
    /// An empty pipe at time zero.
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            relays: Vec::new(),
            flights: Vec::new(),
            log: Vec::new(),
            filter: None,
            now: Duration::ZERO,
            wall_skew: 0,
            delay: DELAY,
            tokens: 0,
            boots: 0,
        }
    }

    /// Adds a relay with key `seed`; returns its index.
    pub fn add_relay(&mut self, seed: u8) -> usize {
        let id = key(seed).node_id();
        let addr = host(1, self.relays.len(), 7000);
        let engine = RelayEngine::new(id, DEFAULT_TTL, [seed; 32]);
        self.relays.push(Relay { engine, addr, id });
        self.relays.len().saturating_sub(1)
    }

    /// Adds a node with key `seed`, at home on relay `home` or direct-only; returns its
    /// index.
    pub fn add_node(&mut self, seed: u8, home: Option<usize>) -> usize {
        let addr = host(0, self.nodes.len(), 4000);
        self.add_node_at(seed, home, addr)
    }

    /// Adds a node at `addr`.
    pub fn add_node_at(&mut self, seed: u8, home: Option<usize>, addr: SocketAddr) -> usize {
        // Seeded entropy never fails, so the index is always a node's.
        if let Some(node) = self.make_node(seed, home, addr) {
            self.nodes.push(node);
        }
        let i = self.nodes.len().saturating_sub(1);
        self.feed(i, Input::Timer);
        i
    }

    /// Replaces node `i` with a fresh process of the same key and address: a restart.
    pub fn restart(&mut self, i: usize, seed: u8, home: Option<usize>) {
        let Some(addr) = self.addr(i) else {
            return;
        };
        let Some(node) = self.make_node(seed, home, addr) else {
            return;
        };
        if let Some(slot) = self.nodes.get_mut(i) {
            *slot = node;
        }
        self.feed(i, Input::Timer);
    }

    fn make_node(&mut self, seed: u8, home: Option<usize>, addr: SocketAddr) -> Option<Node> {
        let key = Arc::new(key(seed));
        let id = key.node_id();
        let home = home
            .and_then(|r| self.relays.get(r))
            .map(|r| HomeRelay::new(r.addr, r.id));
        self.boots = self.boots.wrapping_add(1);
        let mut entropy = [seed; 32];
        let (head, _) = entropy.split_at_mut(8);
        head.copy_from_slice(&self.boots.to_be_bytes());
        Some(Node {
            core: LinkCore::new(key, home, Entropy::Seeded(entropy)).ok()?,
            addr,
            id,
            outputs: Vec::new(),
            quic: Vec::new(),
        })
    }

    /// Node `i`'s core.
    pub fn core(&mut self, i: usize) -> Option<&mut LinkCore> {
        self.nodes.get_mut(i).map(|n| &mut n.core)
    }

    /// Node `i`'s NodeId.
    pub fn id(&self, i: usize) -> Option<NodeId> {
        self.nodes.get(i).map(|n| n.id)
    }

    /// Node `i`'s address.
    pub fn addr(&self, i: usize) -> Option<SocketAddr> {
        self.nodes.get(i).map(|n| n.addr)
    }

    /// Relay `r`'s address and id.
    pub fn relay(&self, r: usize) -> Option<(SocketAddr, NodeId)> {
        self.relays.get(r).map(|r| (r.addr, r.id))
    }

    /// The virtual time.
    pub fn now(&self) -> Duration {
        self.now
    }

    /// Node wall clocks run `ms` ahead (negative: behind) from now on.
    pub fn skew_wall(&mut self, ms: i64) {
        self.wall_skew = self.wall_skew.saturating_add(ms);
    }

    /// Sets the one-way delay.
    pub fn set_delay(&mut self, delay: Duration) {
        self.delay = delay;
    }

    /// Sets the filter every datagram passes when sent.
    pub fn set_filter(&mut self, filter: impl FnMut(&Flight) -> Fate + 'static) {
        self.filter = Some(Box::new(filter));
    }

    /// Removes the filter.
    pub fn clear_filter(&mut self) {
        self.filter = None;
    }

    /// Every datagram sent so far, as sent (before the filter).
    pub fn log(&self) -> &[Flight] {
        &self.log
    }

    /// Takes node `i`'s outputs so far.
    pub fn outputs(&mut self, i: usize) -> Vec<LinkOutput> {
        self.nodes
            .get_mut(i)
            .map(|n| std::mem::take(&mut n.outputs))
            .unwrap_or_default()
    }

    /// Takes the QUIC datagrams node `i` was delivered so far.
    pub fn quic(&mut self, i: usize) -> Vec<(PeerAddr, Vec<u8>)> {
        self.nodes
            .get_mut(i)
            .map(|n| std::mem::take(&mut n.quic))
            .unwrap_or_default()
    }

    fn wall(&self) -> u64 {
        let ms = u64::try_from(self.now.as_millis()).unwrap_or(u64::MAX);
        WALL_START
            .saturating_add(ms)
            .saturating_add_signed(self.wall_skew)
    }

    /// `LinkCore::command` on node `i`.
    pub fn command(&mut self, i: usize, call: CallId, request: LinkCall) {
        let now = self.now;
        if let Some(n) = self.nodes.get_mut(i) {
            n.core.command(now, call, request);
        }
        self.flush();
    }

    /// `LinkCore::session` on node `i`.
    pub fn session(&mut self, i: usize, call: CallId, node: NodeId) {
        let now = self.now;
        if let Some(n) = self.nodes.get_mut(i) {
            n.core.session(now, call, node);
        }
        self.flush();
    }

    /// `LinkCore::send` of a QUIC datagram on node `i`.
    pub fn send_quic(&mut self, i: usize, peer: PeerAddr, bytes: &[u8]) {
        let now = self.now;
        let Some(n) = self.nodes.get_mut(i) else {
            return;
        };
        if let Some(t) = n.core.send(now, peer, bytes) {
            let from = n.addr;
            self.wire(from, t.to(), t.bytes().to_vec());
        }
        self.flush();
    }

    /// Feeds node `i` one input.
    pub fn feed(&mut self, i: usize, input: Input<'_>) {
        let (now, wall) = (self.now, self.wall());
        let Some(n) = self.nodes.get_mut(i) else {
            return;
        };
        if let Some(d) = n.core.handle(now, wall, input)
            && let Input::Datagram { bytes, .. } = input
            && let Some(quic) = bytes.get(d.range())
        {
            n.quic.push((d.peer(), quic.to_vec()));
        }
        self.flush();
    }

    /// Feeds node `i` a datagram `late` after now, before any of its timers run: what a
    /// datagram that beats the next tick sees. Returns what it delivered.
    pub fn datagram_late(
        &mut self,
        i: usize,
        late: Duration,
        from: SocketAddr,
        bytes: &[u8],
    ) -> Option<Delivery> {
        let now = self.now.saturating_add(late);
        let ms = u64::try_from(late.as_millis()).unwrap_or(u64::MAX);
        let wall = self.wall().saturating_add(ms);
        let n = self.nodes.get_mut(i)?;
        n.core.handle(now, wall, Input::Datagram { from, bytes })
    }

    /// A datagram from anywhere, delivered after the pipe delay.
    pub fn inject(&mut self, from: SocketAddr, to: SocketAddr, bytes: Vec<u8>) {
        self.wire(from, to, bytes);
    }

    /// Moves every node's pending transmits and outputs onto the pipe.
    fn flush(&mut self) {
        for i in 0..self.nodes.len() {
            loop {
                let now = self.now;
                let Some(n) = self.nodes.get_mut(i) else {
                    break;
                };
                while let Some(out) = n.core.poll_output() {
                    n.outputs.push(out);
                }
                let Some(t) = n.core.poll_transmit(now) else {
                    break;
                };
                let from = n.addr;
                self.wire(from, t.to(), t.bytes().to_vec());
            }
        }
    }

    fn wire(&mut self, from: SocketAddr, to: SocketAddr, bytes: Vec<u8>) {
        let flight = Flight {
            at: self.now.saturating_add(self.delay),
            from,
            to,
            bytes,
        };
        self.log.push(flight.clone());
        let fate = self.filter.as_mut().map_or(Fate::Deliver, |f| f(&flight));
        match fate {
            Fate::Deliver => self.flights.push(flight),
            Fate::Drop => {}
            Fate::Rewrite(bytes) => self.flights.push(Flight { bytes, ..flight }),
            Fate::Fail(kind) => {
                if let Some(i) = self.nodes.iter().position(|n| n.addr == from) {
                    self.feed(i, Input::SendFailed { to, kind });
                }
            }
        }
    }

    /// Runs until `d` more passed: datagrams arrive in order, timers fire at their deadlines.
    pub fn run_for(&mut self, d: Duration) {
        let end = self.now.saturating_add(d);
        while let Some(at) = self.next_event().filter(|at| *at <= end) {
            self.now = self.now.max(at);
            self.step();
        }
        self.now = end;
        self.step();
    }

    fn next_event(&mut self) -> Option<Duration> {
        let flights = self.flights.iter().map(|f| f.at).min();
        let timers = self.nodes.iter().filter_map(|n| n.core.deadline()).min();
        let next = flights.into_iter().chain(timers).min()?;
        // A deadline in the past fires now; never loop on the same instant forever.
        Some(next.max(self.now).min(self.now.saturating_add(IDLE_STEP)))
    }

    /// Delivers what arrived and fires due timers.
    fn step(&mut self) {
        let now = self.now;
        let (due, rest): (Vec<Flight>, Vec<Flight>) = std::mem::take(&mut self.flights)
            .into_iter()
            .partition(|f| f.at <= now);
        self.flights = rest;
        for f in due {
            self.deliver(f);
        }
        for i in 0..self.nodes.len() {
            let due = self
                .nodes
                .get(i)
                .and_then(|n| n.core.deadline())
                .is_some_and(|t| t <= now);
            if due {
                self.feed(i, Input::Timer);
            }
        }
    }

    fn deliver(&mut self, f: Flight) {
        if let Some(i) = self.nodes.iter().position(|n| n.addr == f.to) {
            let input = Input::Datagram {
                from: f.from,
                bytes: &f.bytes,
            };
            self.feed(i, input);
            return;
        }
        let Some(r) = self.relays.iter().position(|r| r.addr == f.to) else {
            return;
        };
        self.tokens = self.tokens.wrapping_add(1);
        let token = Token::from_bytes(self.tokens.to_be_bytes());
        let now = Now::new(self.now, self.wall() / 1000);
        let Some(relay) = self.relays.get_mut(r) else {
            return;
        };
        relay.engine.on_tick(now);
        let from = relay.addr;
        match relay.engine.handle(now, f.from, &f.bytes, token) {
            EngineOutput::Drop => {}
            EngineOutput::Reply(t) | EngineOutput::Forward(t) => {
                self.wire(from, t.dst(), t.bytes().to_vec());
            }
        }
    }
}
