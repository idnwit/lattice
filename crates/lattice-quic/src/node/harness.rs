//! Two `Node`s over a fake datagram pipe with injected time (12-node.md, rule 23).
//!
//! No tokio, no socket. The harness pulls transmits after each input, as the owner loop
//! does (rule 5). The pipe can drop, delay, rewrite source addresses and fail sends.

use super::{CallId, Cmd, Input, Node, Output, Pull, Seeds, Value};
use bytes::BytesMut;
use lattice_key::{NodeId, NodeKey, SecretKeyBytes};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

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
}

/// One datagram on the wire.
struct InFlight {
    at: Duration,
    from: SocketAddr,
    to: SocketAddr,
    bytes: Vec<u8>,
}

/// Two nodes, `0` (the deck) and `1` (the worker), and the pipe between them.
pub(super) struct Harness {
    epoch: Instant,
    pub(super) now: Duration,
    pub(super) peers: [Peer; 2],
    wire: Vec<InFlight>,
    pub(super) delay: Duration,
    /// Sends from this side fail with `ConnectionRefused` (a local send error).
    pub(super) fail_from: Option<usize>,
    /// Datagrams from this side vanish on the wire.
    pub(super) drop_from: Option<usize>,
    /// Datagrams from this side arrive from this address instead (a NAT rebinding).
    pub(super) rewrite_from: Option<(usize, SocketAddr)>,
    pub(super) failed_sends: usize,
    /// Sends from this side meet `WouldBlock`: one datagram is held (rule 5).
    pub(super) would_block: Option<usize>,
    pulls: [Pull; 2],
    /// Every datagram each side sent, in order.
    sent: [Vec<Vec<u8>>; 2],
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
    }
}

fn peer(epoch: Instant, seed: u8, run: u8, addr: SocketAddr) -> Peer {
    let key = Arc::new(key(seed));
    let id = key.node_id();
    let node = Node::new(key, epoch, Some(seeds(seed, run))).expect("test node");
    Peer {
        node,
        id,
        addr,
        seed,
        replies: BTreeMap::new(),
        exited: false,
        forgot: 0,
    }
}

impl Harness {
    pub(super) fn new() -> Self {
        let epoch = Instant::now();
        Self {
            epoch,
            now: Duration::ZERO,
            peers: [
                peer(epoch, 2, 0, "10.0.0.2:2000".parse().expect("addr")),
                peer(epoch, 1, 0, "10.0.0.1:1000".parse().expect("addr")),
            ],
            wire: Vec::new(),
            delay: DELAY,
            fail_from: None,
            drop_from: None,
            rewrite_from: None,
            failed_sends: 0,
            would_block: None,
            pulls: [Pull::default(), Pull::default()],
            sent: [Vec::new(), Vec::new()],
            trace: Vec::new(),
            failed: Vec::new(),
            next_id: 0,
        }
    }

    /// Replaces side `i` with a fresh node of the same key at the same address, as a
    /// process restart does. Its seeds differ, as a new process's would.
    pub(super) fn restart(&mut self, i: usize) {
        let (seed, addr) = (self.peers[i].seed, self.peers[i].addr);
        self.peers[i] = peer(self.epoch, seed, 7, addr);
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
        for out in p.node.handle(self.now, wall, input) {
            self.trace.push((self.now, i, format!("{out:?}")));
            match out {
                Output::Reply { id, value } => {
                    p.replies.insert(id, value);
                }
                Output::Exit => p.exited = true,
                Output::Forget { .. } => p.forgot += 1,
                Output::Publish { .. } => {}
            }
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
            for i in 0..2 {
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
        self.sent[i].push(bytes.clone());
        if self.drop_from == Some(i) {
            return;
        }
        let from = match self.rewrite_from {
            Some((side, addr)) if side == i => addr,
            _ => self.peers[i].addr,
        };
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
        self.sent[i].get(before).cloned()
    }

    /// Delivers what is due, then moves time to the next delivery or deadline and fires
    /// due timers. `false` when nothing is left to happen.
    pub(super) fn step(&mut self) -> bool {
        self.deliver_due();
        let next_wire = self.wire.iter().map(|d| d.at).min();
        let deadlines = (0..2).filter_map(|i| self.deadline(i));
        let Some(next) = next_wire.into_iter().chain(deadlines).min() else {
            return false;
        };
        self.now = self.now.max(next);
        self.deliver_due();
        for i in 0..2 {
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
            let Some(i) = self.peers.iter().position(|p| p.addr == d.to) else {
                continue;
            };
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

    /// Runs until `now` passed `d` more, or nothing is left to happen.
    pub(super) fn run_for(&mut self, d: Duration) {
        let end = self.now + d;
        while self.now < end && self.step() {}
        self.now = self.now.max(end);
    }

    /// Runs until side `i` has the reply to `id`, at most `limit`; takes it.
    pub(super) fn wait(&mut self, i: usize, id: CallId, limit: Duration) -> Option<Value> {
        let end = self.now + limit;
        while !self.peers[i].replies.contains_key(&id) && self.now < end && self.step() {}
        self.take(i, id)
    }
}
