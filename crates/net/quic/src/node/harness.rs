//! `Node`s over a fake datagram pipe with injected time (12-node.md, rule 23).
//!
//! No tokio, no socket. The harness pulls transmits after each input, as the owner loop
//! does (rule 5). The pipe can drop, delay, rewrite source addresses and fail sends. With
//! [`Harness::with_relay`] in-process `MemRelay`s sit in the pipe. Pushed reads land
//! in a queue per receive half that stands for its channel, as the owner loop's would
//! (rule 17).

use super::{CallId, Cmd, ConnKey, Input, Node, Output, Pull, Seeds};
use crate::msg::{Shown, Value};
use bytes::BytesMut;
use lattice_key::{NodeId, NodeKey, SecretKeyBytes};
use lattice_link::harness::{Mapping, MemRelay, Nat};
use lattice_link::{HomeRelay, LinkCall, LinkReply, Reached};
use lattice_transport::TransportError;
use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

mod reads;

/// One-way delay of the pipe unless a test sets another.
const DELAY: Duration = Duration::from_millis(10);

/// Upper bound of the transmits pulled per flush, as the loop's `LOOP_BUDGET` would.
const PULL_LIMIT: usize = 10_000;

/// A node key from a fixed seed.
pub(super) fn key(seed: u8) -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
}

/// One side of the pipe.
pub(super) struct Peer {
    pub(super) node: Node,
    pub(super) id: NodeId,
    pub(super) addr: SocketAddr,
    seed: u8,
    pub(super) replies: BTreeMap<CallId, Value>,
    pub(super) exited: bool,
    pub(super) forgot: usize,
    /// The last status published per connection (rule 12).
    pub(super) shown: BTreeMap<ConnKey, Shown>,
    /// Each receive half's channel (rule 17).
    reads: reads::Reads,
}

/// One datagram on the wire.
struct InFlight {
    at: Duration,
    from: SocketAddr,
    to: SocketAddr,
    bytes: Vec<u8>,
}

/// Nodes, `0` (the deck) and `1` (the worker) first, and the pipe between them.
pub(super) struct Harness {
    pub(super) epoch: Instant,
    pub(super) now: Duration,
    pub(super) peers: Vec<Peer>,
    wire: Vec<InFlight>,
    pub(super) delay: Duration,
    /// Sends from this side fail with `ConnectionRefused` (a local send error).
    pub(super) fail_from: Option<usize>,
    /// Datagrams from this side vanish on the wire.
    pub(super) drop_from: Option<usize>,
    /// Datagrams from this side arrive from this address instead (a NAT rebinding).
    pub(super) rewrite_from: Option<(usize, SocketAddr)>,
    pub(super) failed_sends: usize,
    /// Datagrams to this side vanish on the wire.
    pub(super) drop_to: Option<usize>,
    /// The relays in the pipe; `R` first.
    pub(super) relays: Vec<MemRelay>,
    /// Sends from this side meet `WouldBlock`: one datagram is held (rule 5).
    pub(super) would_block: Option<usize>,
    /// The NAT in front of each side, if any (13-path-control.md, rules 30, 31).
    nats: Vec<Option<Nat>>,
    /// Datagrams between these two IPs vanish: a cut direct path.
    pub(super) cut: Option<(IpAddr, IpAddr)>,
    pulls: Vec<Pull>,
    /// Every datagram each side sent, in order, with its destination.
    pub(super) sent: Vec<Vec<(SocketAddr, Vec<u8>)>>,
    /// Every output, in order, with its time: the trace of a run.
    pub(super) trace: Vec<(Duration, usize, String)>,
    /// Sends that failed, fed back as `SendFailed` after the pull.
    failed: Vec<(usize, SocketAddr)>,
    next_id: u64,
}

fn seeds(seed: u8, run: u8) -> Seeds {
    Seeds {
        rng: [seed ^ run; 32],
        cids: [seed.wrapping_add(100) ^ run; 32],
        link: [seed.wrapping_add(50) ^ run; 32],
    }
}

fn peer(epoch: Instant, seed: u8, run: u8, addr: SocketAddr, home: Option<HomeRelay>) -> Peer {
    let key = Arc::new(key(seed));
    let id = key.node_id();
    let node = Node::new(key, epoch, Some(seeds(seed, run)), home).expect("test node");
    Peer {
        node,
        id,
        addr,
        seed,
        replies: BTreeMap::new(),
        exited: false,
        forgot: 0,
        shown: BTreeMap::new(),
        reads: reads::Reads::default(),
    }
}

/// The address of relay `i` in the pipe.
pub(super) fn relay_addr(i: u8) -> SocketAddr {
    SocketAddr::from(([10, 0, 9, i], 3478))
}

impl Harness {
    /// Two direct-only nodes.
    pub(super) fn new() -> Self {
        Self::build(None, Vec::new())
    }

    /// Two relay-mode nodes registered at relay `R` (seed 100); `extra` more relays in the
    /// pipe, at `relay_addr(1..)`.
    pub(super) fn with_relay(extra: u8) -> Self {
        let relays: Vec<MemRelay> = (0..=extra)
            .map(|i| MemRelay::new(relay_addr(i), 100 + i))
            .collect();
        Self::build(Some(relays[0].home()), relays)
    }

    /// [`Self::with_relay`] with both sides behind per-destination NATs, which no punch
    /// crosses: the pair stays on the relay (13-path-control.md, Limitations 9).
    pub(super) fn relay_only() -> Self {
        let mut h = Self::with_relay(0);
        h.behind_nat(0, Mapping::PerDestination);
        h.behind_nat(1, Mapping::PerDestination);
        h
    }

    fn build(home: Option<HomeRelay>, relays: Vec<MemRelay>) -> Self {
        let epoch = Instant::now();
        Self {
            epoch,
            now: Duration::ZERO,
            peers: vec![
                peer(epoch, 2, 0, "10.0.0.2:2000".parse().expect("addr"), home),
                peer(epoch, 1, 0, "10.0.0.1:1000".parse().expect("addr"), home),
            ],
            wire: Vec::new(),
            delay: DELAY,
            fail_from: None,
            drop_from: None,
            rewrite_from: None,
            failed_sends: 0,
            drop_to: None,
            relays,
            would_block: None,
            nats: vec![None, None],
            cut: None,
            pulls: vec![Pull::default(), Pull::default()],
            sent: vec![Vec::new(), Vec::new()],
            trace: Vec::new(),
            failed: Vec::new(),
            next_id: 0,
        }
    }

    /// Replaces side `i` with a fresh node of the same key at the same address, as a
    /// process restart does. Its seeds differ, as a new process's would.
    pub(super) fn restart(&mut self, i: usize) {
        let (seed, addr) = (self.peers[i].seed, self.peers[i].addr);
        let home = self.relays.first().map(MemRelay::home);
        self.peers[i] = peer(self.epoch, seed, 7, addr, home);
    }

    /// Side `i` keeps its link key but shows the key of `seed` in TLS: a node whose QUIC
    /// handshake proves another key than its link session (15-link.md, rule 16).
    pub(super) fn swap_tls(&mut self, i: usize, seed: u8) {
        let node = &mut self.peers[i].node;
        node.identity = crate::tls::Identity::new(Arc::new(key(seed)));
        let server = node.identity.server_config().expect("server config");
        node.endpoint.set_server_config(Some(Arc::new(server)));
    }

    /// One more node with the key of `seed` at `10.0.0.<seed>`, homed like the others;
    /// its index.
    pub(super) fn add(&mut self, seed: u8) -> usize {
        let addr = SocketAddr::from(([10, 0, 0, seed], 1000 + u16::from(seed)));
        let home = self.relays.first().map(MemRelay::home);
        self.peers.push(peer(self.epoch, seed, 0, addr, home));
        self.pulls.push(Pull::default());
        self.nats.push(None);
        self.sent.push(Vec::new());
        self.peers.len() - 1
    }

    /// Puts side `i` behind its own NAT with `mapping`, at public IP `203.0.113.<i + 1>`;
    /// its own address is reachable only through it from then on. Call before any traffic.
    pub(super) fn behind_nat(&mut self, i: usize, mapping: Mapping) {
        let n = u8::try_from(i + 1).expect("few sides");
        let public = IpAddr::from([203, 0, 113, n]);
        self.nats[i] = Some(Nat::new(public, self.peers[i].addr, mapping));
    }

    /// Side `i`'s NAT public IP.
    pub(super) fn public_ip(&self, i: usize) -> IpAddr {
        self.nats[i]
            .as_ref()
            .map_or(self.peers[i].addr.ip(), Nat::public)
    }

    /// Side `i`'s NAT reboots.
    pub(super) fn reset_nat(&mut self, i: usize) {
        if let Some(nat) = self.nats[i].as_mut() {
            nat.reset();
        }
    }

    /// Side `i` reaches side `j` (15-link.md, rule 19: hosts `reach` before `connect`):
    /// through relay `R` when the pipe has one, else at `j`'s address.
    pub(super) fn reach(&mut self, i: usize, j: usize) -> Result<Reached, TransportError> {
        let addr = self
            .relays
            .first()
            .map_or(self.peers[j].addr, MemRelay::addr);
        let node = self.peers[j].id;
        let call = LinkCall::Reach {
            node,
            addr,
            pin: None,
        };
        let id = self.cmd(i, Cmd::Link(call));
        match self.wait(i, id, Duration::from_secs(10)) {
            Some(Value::Link(LinkReply::Reached(r))) => r,
            other => panic!("no reach reply: {other:?}"),
        }
    }

    /// Feeds `input` to side `i`, records its outputs, and pulls transmits.
    pub(super) fn input(&mut self, i: usize, input: Input) {
        self.feed(i, input);
        self.flush();
    }

    fn feed(&mut self, i: usize, input: Input) {
        let p = &mut self.peers[i];
        if p.exited {
            return;
        }
        let wall = SystemTime::UNIX_EPOCH + self.now;
        let mut room = None;
        for out in p.node.handle(self.now, wall, input) {
            self.trace.push((self.now, i, format!("{out:?}")));
            match out {
                Output::Reply { id, value } => {
                    p.replies.insert(id, value);
                }
                Output::Exit => p.exited = true,
                Output::Forget { .. } => p.forgot += 1,
                Output::Publish { conn, shown } => {
                    p.shown.insert(conn, shown);
                }
                Output::Read { conn, stream, item } => p.reads.push((conn, stream), item),
                Output::ReadFull { conn, stream } => {
                    p.reads.set_full((conn, stream));
                    room = Some((conn, stream));
                }
                Output::Relays(_) => {}
            }
        }
        // A channel the reader drained meanwhile has room at once, as the loop's permit
        // wait would see.
        if let Some(input) = room.and_then(|key| self.peers[i].reads.room(key)) {
            self.feed(i, input);
        }
    }

    /// Sends `cmd` to side `i`; its reply lands in `replies` under the returned id.
    pub(super) fn cmd(&mut self, i: usize, cmd: Cmd) -> CallId {
        self.next_id += 1;
        let id = CallId(self.next_id);
        self.input(i, Input::Command { id, cmd });
        id
    }

    /// Takes the reply to `id` from side `i`.
    pub(super) fn take(&mut self, i: usize, id: CallId) -> Option<Value> {
        self.peers[i].replies.remove(&id)
    }

    /// Pulls every transmit of both sides onto the wire (rule 5).
    fn flush(&mut self) {
        loop {
            for i in 0..self.peers.len() {
                for _ in 0..PULL_LIMIT {
                    if self.peers[i].exited {
                        break;
                    }
                    let Some(t) = self.pulls[i].next(&mut self.peers[i].node, self.now) else {
                        break;
                    };
                    if self.would_block == Some(i) {
                        self.pulls[i].hold(t);
                        break;
                    }
                    self.send(i, t.to, t.bytes);
                }
            }
            if self.failed.is_empty() {
                return;
            }
            for (i, to) in std::mem::take(&mut self.failed) {
                let kind = std::io::ErrorKind::ConnectionRefused;
                self.feed(i, Input::SendFailed { to, kind });
            }
        }
    }

    fn send(&mut self, i: usize, to: SocketAddr, bytes: Vec<u8>) {
        if self.fail_from == Some(i) {
            self.failed_sends += 1;
            self.failed.push((i, to));
            return;
        }
        self.sent[i].push((to, bytes.clone()));
        if self.drop_from == Some(i) {
            return;
        }
        let from = match (self.rewrite_from, self.nats[i].as_mut()) {
            (Some((side, addr)), _) if side == i => addr,
            (_, Some(nat)) => nat.out(to),
            _ => self.peers[i].addr,
        };
        let ends = [from.ip(), to.ip()];
        if self
            .cut
            .is_some_and(|(x, y)| ends.contains(&x) && ends.contains(&y))
        {
            return;
        }
        let at = self.now + self.delay;
        self.wire.push(InFlight {
            at,
            from,
            to,
            bytes,
        });
    }

    /// The datagram side `i` holds after `WouldBlock`.
    pub(super) fn held(&self, i: usize) -> Option<Vec<u8>> {
        self.pulls[i].held().map(<[u8]>::to_vec)
    }

    /// How many datagrams side `i` sent.
    pub(super) fn sent_from(&self, i: usize) -> usize {
        self.sent[i].len()
    }

    /// The socket of side `i` is writable again: pulls, and returns the first datagram it
    /// sent then.
    pub(super) fn writable(&mut self, i: usize) -> Option<Vec<u8>> {
        let before = self.sent[i].len();
        self.flush();
        self.sent[i].get(before).map(|s| s.1.clone())
    }

    /// Delivers what is due, then moves time to the next delivery or deadline and fires
    /// due timers. `false` when nothing is left to happen.
    pub(super) fn step(&mut self) -> bool {
        self.step_to(Duration::MAX)
    }

    /// [`Self::step`], but never past `end`: `false` once nothing happens by then.
    fn step_to(&mut self, end: Duration) -> bool {
        self.deliver_due();
        let next_wire = self.wire.iter().map(|d| d.at).min();
        let deadlines: Vec<Duration> = (0..self.peers.len())
            .filter_map(|i| self.deadline(i))
            .collect();
        let Some(next) = next_wire.into_iter().chain(deadlines).min() else {
            return false;
        };
        if next > end {
            return false;
        }
        self.now = self.now.max(next);
        self.deliver_due();
        for i in 0..self.peers.len() {
            if self.deadline(i).is_some_and(|d| d <= self.now) {
                self.input(i, Input::Timer);
            }
        }
        true
    }

    fn deadline(&mut self, i: usize) -> Option<Duration> {
        let p = &mut self.peers[i];
        if p.exited {
            return None;
        }
        p.node.deadline()
    }

    fn deliver_due(&mut self) {
        while let Some(pos) = self.wire.iter().position(|d| d.at <= self.now) {
            let d = self.wire.remove(pos);
            if let Some(r) = self.relays.iter().position(|r| r.addr() == d.to) {
                self.relay(r, d.from, &d.bytes);
                continue;
            }
            let rewritten = self.rewrite_from.filter(|(_, a)| *a == d.to).map(|r| r.0);
            let nats = &self.nats;
            let at = self
                .peers
                .iter()
                .enumerate()
                .position(|(i, p)| match &nats[i] {
                    Some(nat) => nat.into_inside(d.from, d.to).is_some(),
                    None => p.addr == d.to,
                });
            let Some(i) = at.or(rewritten) else {
                continue;
            };
            if self.drop_to == Some(i) {
                continue;
            }
            let bytes = BytesMut::from(&d.bytes[..]);
            self.input(
                i,
                Input::Datagram {
                    from: d.from,
                    bytes,
                },
            );
        }
    }

    /// Relay `r` handles one datagram, as `lattice-relay` does, and its answer goes on the
    /// wire.
    fn relay(&mut self, r: usize, from: SocketAddr, bytes: &[u8]) {
        let relay: &mut MemRelay = &mut self.relays[r];
        let out = MemRelay::handle(relay, self.now, self.now.as_secs(), from, bytes);
        if let Some((to, bytes)) = out {
            self.wire.push(InFlight {
                at: self.now + self.delay,
                from: relay.addr(),
                to,
                bytes,
            });
        }
    }

    /// Runs until `now` passed `d` more, or nothing is left to happen.
    pub(super) fn run_for(&mut self, d: Duration) {
        let end = self.now + d;
        while self.now < end && self.step_to(end) {}
        self.now = self.now.max(end);
    }

    /// Runs until side `i` has the reply to `id`, at most `limit`; takes it.
    pub(super) fn wait(&mut self, i: usize, id: CallId, limit: Duration) -> Option<Value> {
        let end = self.now + limit;
        while !self.peers[i].replies.contains_key(&id) && self.now < end && self.step_to(end) {}
        self.take(i, id)
    }
}
