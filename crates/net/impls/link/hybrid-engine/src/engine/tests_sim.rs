//! A simulated network of engines and relays on one global clock.
//!
//! Every node and relay has its own monotonic clock. A sleeping one is off the
//! network and its engine is not driven; its clock either keeps running or
//! freezes, as monotonic clocks do across a suspend.

use super::state::*;
use crate::{HybridConfig, HybridInput, HybridOutput};
use bytes::Bytes;
use lattice_identity::NodeKey;
use lattice_link_contract::{Chain, NodeId, PeerState};
use lattice_link_crypto::{Entropy, relay_nonce_mac, relay_proof_decision};
use lattice_relay_proto::{
    RelayFrame, RelayServerConfig, RelayServerEngine, VerifyDecision, is_relay_datagram,
};
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::time::Duration;

pub(crate) const TICK: Duration = Duration::from_millis(250);
pub(crate) const RETURN_BOUND: Duration = Duration::from_secs(30);

type Verifier = fn(&NodeId, &[u8; 32], &[u8; 64]) -> VerifyDecision;
type Mac = Box<dyn FnMut(&[u8]) -> [u8; 32]>;
type Server = RelayServerEngine<NodeId, Verifier, Mac>;

/// A node or relay clock and whether it is on the network.
#[derive(Debug, Default, Clone, Copy)]
struct Clock {
    asleep: bool,
    freeze: bool,
    lost: Duration,
}

struct Node {
    engine: HybridEngine,
    address: SocketAddr,
    clock: Clock,
    received: Vec<(NodeId, Vec<u8>)>,
    /// `Paired` and `Proved` outputs, in order.
    events: Vec<HybridOutput>,
}

struct Relay {
    server: Server,
    address: SocketAddr,
    clock: Clock,
    boot: u8,
}

pub(crate) struct Sim {
    now: Duration,
    nodes: Vec<Node>,
    relays: Vec<Relay>,
    wire: VecDeque<(SocketAddr, SocketAddr, Bytes)>,
    /// Lost datagrams per thousand.
    pub(crate) loss: u32,
    /// Drops this many `register` datagrams before any reaches a relay.
    pub(crate) drop_registers: u32,
    /// Loses the datagram sent this many datagrams from now.
    pub(crate) drop_nth: Option<usize>,
    /// Every datagram that was sent.
    pub(crate) sent: Vec<Bytes>,
    random: u64,
}

pub(crate) fn address(host: u8, port: u16) -> SocketAddr {
    SocketAddr::from(([10, 0, 0, host], port))
}

fn entropy(seed: u8) -> impl FnMut() -> HybridEntropy {
    let mut counter = 0u32;
    move || {
        counter = counter.wrapping_add(1);
        let mut material = [seed; 32];
        material[..4].copy_from_slice(&counter.to_be_bytes());
        HybridEntropy {
            entropy: Entropy::Seeded(material),
            boot: u64::from(seed) + 1,
            session_candidate: u32::from(seed) * 1_000_000 + counter,
        }
    }
}

fn server(boot: u8) -> Server {
    let mac: Mac = Box::new(relay_nonce_mac([boot; 32]));
    RelayServerEngine::new(
        RelayServerConfig::default(),
        relay_proof_decision as Verifier,
        mac,
    )
}

impl Sim {
    pub(crate) fn new(seed: u64) -> Self {
        Self {
            now: Duration::ZERO,
            nodes: Vec::new(),
            relays: Vec::new(),
            wire: VecDeque::new(),
            loss: 0,
            drop_registers: 0,
            drop_nth: None,
            sent: Vec::new(),
            random: seed | 1,
        }
    }

    pub(crate) fn reseed(&mut self, seed: u64) {
        self.random = seed | 1;
    }

    pub(crate) fn relay(&mut self, address: SocketAddr) -> usize {
        self.relays.push(Relay {
            server: server(1),
            address,
            clock: Clock::default(),
            boot: 1,
        });
        self.relays.len() - 1
    }

    /// A worker registers at `relay`.
    pub(crate) fn worker(&mut self, seed: u8, at: SocketAddr, relay: usize) -> usize {
        let relay = self.relays[relay].address;
        let key = NodeKey::from_seed([seed; 32]);
        let engine = HybridEngine::from_key(key, HybridConfig { relay }, entropy(seed));
        self.add(engine, at)
    }

    /// A client has no relay setting.
    pub(crate) fn client(&mut self, seed: u8, at: SocketAddr) -> usize {
        let key = NodeKey::from_seed([seed; 32]);
        self.add(HybridEngine::without_relay(key, entropy(seed)), at)
    }

    fn add(&mut self, engine: HybridEngine, address: SocketAddr) -> usize {
        self.nodes.push(Node {
            engine,
            address,
            clock: Clock::default(),
            received: Vec::new(),
            events: Vec::new(),
        });
        self.nodes.len() - 1
    }

    /// Mutual pins; the client learns the worker's relayed chain.
    pub(crate) fn pair(&mut self, client: usize, worker: usize, relay: usize) {
        let chain = Chain::relayed(self.relays[relay].address);
        let (client_id, worker_id) = (self.id(client), self.id(worker));
        let now = self.local(client);
        let engine = &mut self.nodes[client].engine;
        engine.pin(now, worker_id).expect("pin worker");
        engine.add_chains(now, worker_id, &[chain]).expect("chains");
        let now = self.local(worker);
        self.nodes[worker]
            .engine
            .pin(now, client_id)
            .expect("pin client");
        self.settle();
    }

    pub(crate) fn id(&self, node: usize) -> NodeId {
        self.nodes[node].engine.local_id()
    }

    pub(crate) fn engine(&self, node: usize) -> &HybridEngine {
        &self.nodes[node].engine
    }

    fn local(&self, node: usize) -> Duration {
        self.now.saturating_sub(self.nodes[node].clock.lost)
    }

    pub(crate) fn sleep(&mut self, node: usize, freeze: bool) {
        self.nodes[node].clock.asleep = true;
        self.nodes[node].clock.freeze = freeze;
    }

    pub(crate) fn wake(&mut self, node: usize) {
        self.nodes[node].clock.asleep = false;
    }

    pub(crate) fn relay_down(&mut self, relay: usize, freeze: bool) {
        self.relays[relay].clock.asleep = true;
        self.relays[relay].clock.freeze = freeze;
    }

    pub(crate) fn relay_up(&mut self, relay: usize) {
        self.relays[relay].clock.asleep = false;
    }

    /// A relay process restart: empty state and a new boot secret.
    pub(crate) fn relay_restart(&mut self, relay: usize) {
        let relay = &mut self.relays[relay];
        relay.boot = relay.boot.wrapping_add(1);
        relay.server = server(relay.boot);
    }

    /// Junk `INIT` frames from `sources` unknown addresses (CX-79).
    pub(crate) fn flood_init(&mut self, target: usize, sources: u16) {
        let mut junk = vec![crate::TAG_INIT; 1 + super::wire::INIT_BODY_LEN];
        junk[1] = 0xa5;
        let junk = Bytes::from(junk);
        for source in 0..sources {
            self.nodes[target].engine.handle(HybridInput::Datagram {
                from: address(200, 10_000 + source),
                bytes: junk.clone(),
            });
        }
        self.settle();
    }

    /// The client process restarts at the same address with a fresh engine.
    pub(crate) fn restart_client(&mut self, node: usize, seed: u8) {
        let key = NodeKey::from_seed([seed; 32]);
        let mut draws = entropy(seed);
        let restarted = move || {
            let mut next = draws();
            next.boot += 1_000;
            next.session_candidate += 500_000;
            next
        };
        self.nodes[node].engine = HybridEngine::without_relay(key, restarted);
    }

    pub(crate) fn move_node(&mut self, node: usize, to: SocketAddr) {
        self.nodes[node].address = to;
    }

    /// Advances the global clock, ticking everything awake every [`TICK`].
    pub(crate) fn run(&mut self, span: Duration) {
        let end = self.now + span;
        while self.now < end {
            let step = TICK.min(end - self.now);
            self.now += step;
            for node in &mut self.nodes {
                if node.clock.asleep && node.clock.freeze {
                    node.clock.lost += step;
                }
            }
            for relay in &mut self.relays {
                if relay.clock.asleep && relay.clock.freeze {
                    relay.clock.lost += step;
                }
            }
            for index in 0..self.nodes.len() {
                let now = self.local(index);
                let node = &mut self.nodes[index];
                if !node.clock.asleep {
                    node.engine.handle(HybridInput::Timer { now });
                }
            }
            self.settle();
        }
    }

    /// Moves every queued datagram until the network is quiet.
    pub(crate) fn settle(&mut self) {
        for _ in 0..10_000 {
            self.collect();
            let Some((from, to, bytes)) = self.wire.pop_front() else {
                return;
            };
            self.deliver(from, to, &bytes);
        }
        panic!("case=network_never_quiet");
    }

    fn collect(&mut self) {
        for node in &mut self.nodes {
            while let Some(output) = node.engine.poll_output() {
                match output {
                    HybridOutput::Transmit(transmit) if !node.clock.asleep => {
                        self.wire.push_back((
                            node.address,
                            transmit.to(),
                            transmit.bytes().clone(),
                        ));
                    }
                    HybridOutput::Datagram { peer, bytes } => {
                        node.received.push((peer, bytes.to_vec()));
                    }
                    event @ (HybridOutput::Paired { .. } | HybridOutput::Proved { .. }) => {
                        node.events.push(event);
                    }
                    _ => {}
                }
            }
        }
    }

    pub(crate) fn input(&mut self, node: usize, input: impl FnOnce(Duration) -> HybridInput) {
        let input = input(self.local(node));
        self.nodes[node].engine.handle(input);
        self.settle();
    }

    pub(crate) fn events(&mut self, node: usize) -> Vec<HybridOutput> {
        std::mem::take(&mut self.nodes[node].events)
    }

    pub(crate) fn pin(&mut self, node: usize, peer: usize) {
        let (id, now) = (self.id(peer), self.local(node));
        self.nodes[node].engine.pin(now, id).expect("pin");
        self.settle();
    }

    pub(crate) fn add_chain(&mut self, node: usize, peer: usize, chain: Chain) {
        let (id, now) = (self.id(peer), self.local(node));
        let engine = &mut self.nodes[node].engine;
        engine.add_chains(now, id, &[chain]).expect("chains");
        self.settle();
    }

    /// Delivers `bytes` to `node` again, from `from`.
    pub(crate) fn replay(&mut self, node: usize, from: SocketAddr, bytes: Bytes) {
        let engine = &mut self.nodes[node].engine;
        engine.handle(HybridInput::Datagram { from, bytes });
        self.settle();
    }

    /// The worker process restarts with a fresh engine that knows no peer.
    pub(crate) fn restart_worker(&mut self, node: usize, seed: u8, relay: usize) {
        let relay = self.relays[relay].address;
        let key = NodeKey::from_seed([seed; 32]);
        let mut draws = entropy(seed);
        let restarted = move || {
            let mut next = draws();
            next.boot += 1_000;
            next.session_candidate += 500_000;
            next
        };
        self.nodes[node].engine = HybridEngine::from_key(key, HybridConfig { relay }, restarted);
    }

    fn dropped(&mut self, bytes: &[u8]) -> bool {
        self.sent.push(Bytes::copy_from_slice(bytes));
        match self.drop_nth {
            Some(0) => {
                self.drop_nth = None;
                return true;
            }
            Some(left) => self.drop_nth = Some(left - 1),
            None => {}
        }
        let register = bytes.first().is_some_and(|byte| is_relay_datagram(*byte))
            && matches!(
                RelayFrame::<NodeId>::decode(bytes),
                Ok(RelayFrame::Register { .. })
            );
        if register && self.drop_registers > 0 {
            self.drop_registers -= 1;
            return true;
        }
        // xorshift: deterministic per seed.
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random % 1_000 < u64::from(self.loss)
    }

    fn deliver(&mut self, from: SocketAddr, to: SocketAddr, bytes: &Bytes) {
        if self.dropped(bytes) {
            return;
        }
        if let Some(relay) = self.relays.iter_mut().find(|relay| relay.address == to) {
            if relay.clock.asleep {
                return;
            }
            let Ok(frame) = RelayFrame::<NodeId>::decode(bytes) else {
                return;
            };
            let now = self.now.saturating_sub(relay.clock.lost);
            if let Some(reply) = relay.server.handle_at(from, frame, now).transmit() {
                let packet = (to, reply.to(), reply.bytes().clone());
                self.wire.push_back(packet);
            }
        } else if let Some(node) = self
            .nodes
            .iter_mut()
            .find(|node| node.address == to && !node.clock.asleep)
        {
            node.engine.handle(HybridInput::Datagram {
                from,
                bytes: bytes.clone(),
            });
        }
    }

    /// Both sides `up` and one payload each way arrives.
    pub(crate) fn connected(&mut self, a: usize, b: usize) -> bool {
        self.sends(a, b) && self.sends(b, a)
    }

    fn sends(&mut self, from: usize, to: usize) -> bool {
        let (from_id, to_id) = (self.id(from), self.id(to));
        if self.nodes[from].engine.state(to_id) != Some(PeerState::Up) {
            return false;
        }
        let marker = vec![PAYLOAD_MARKER, from as u8, to as u8];
        self.nodes[to].received.clear();
        let now = self.local(from);
        self.nodes[from].engine.send_payload(now, to_id, &marker);
        self.settle();
        self.nodes[to].received.contains(&(from_id, marker))
    }

    /// Runs until `a` and `b` are connected; `None` when `bound` passes first.
    pub(crate) fn connects_within(&mut self, a: usize, b: usize, bound: Duration) -> bool {
        let end = self.now + bound;
        loop {
            if self.connected(a, b) {
                return true;
            }
            if self.now >= end {
                return false;
            }
            self.run(TICK);
        }
    }

    pub(crate) fn session_index(&self, node: usize, peer: usize) -> Option<u32> {
        let id = self.id(peer);
        self.nodes[node]
            .engine
            .peers
            .get(&id)?
            .session
            .as_ref()
            .map(|state| state.session.session_index())
    }
}

const PAYLOAD_MARKER: u8 = crate::PAYLOAD_BIT;
