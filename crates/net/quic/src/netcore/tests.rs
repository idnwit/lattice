//! `NetCore` invariant tests (10-netcore.md › Invariants): timestamped events in, actions
//! and state out. No network is simulated. Shared helpers for the other test modules.

use super::*;
use lattice_key::SecretKeyBytes;
use lattice_relay_proto::{ObservedAddr, PeerMsg, RelayMsg, Token, decode, encode};

/// Scenario times are ms from t = 0, which sits this far into the node's clock, so negative
/// times exist (11-recovery-scenarios.md).
const T0: i64 = 1_000_000;
/// The wall clock at the node's start, UNIX ms.
const WALL0: u64 = 1_700_000_000_000;

pub(super) fn key(seed: u8) -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
}

pub(super) fn id(seed: u8) -> NodeId {
    key(seed).node_id()
}

pub(super) fn sock(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

/// The home relay `R`.
pub(super) fn r() -> SocketAddr {
    sock(7400)
}

/// Another relay, of a dialed peer.
pub(super) fn x() -> SocketAddr {
    sock(7500)
}

/// The worker: the peer in every scenario.
pub(super) fn worker() -> NodeId {
    id(1)
}

/// Scenario time `ms` on the node's clock.
pub(super) fn t(ms: i64) -> Duration {
    Duration::from_millis(u64::try_from(T0 + ms).expect("after the node started"))
}

pub(super) fn wire(msg: &RelayMsg<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    encode(msg, &mut out);
    out
}

pub(super) fn reg_ok(nonce: [u8; 16], port: u16, token: u8) -> Vec<u8> {
    wire(&RelayMsg::RegOk {
        token: Token::from_bytes([token; 8]),
        observed: ObservedAddr::new(sock(port)),
        ttl: 90,
        nonce,
    })
}

pub(super) fn cookie(relay_id: Option<NodeId>, nonce: [u8; 16]) -> Vec<u8> {
    wire(&RelayMsg::Cookie {
        cookie: [9; 16],
        nonce,
        relay_id,
    })
}

pub(super) fn pong(port: u16) -> Vec<u8> {
    wire(&RelayMsg::Pong {
        observed: ObservedAddr::new(sock(port)),
    })
}

pub(super) fn recv(src: NodeId) -> Vec<u8> {
    wire(&RelayMsg::Recv {
        src,
        packet: &[0x40],
    })
}

/// A `RECV` from the worker carrying `msg` (13-path-control.md, rule 2).
pub(super) fn recv_peer(msg: PeerMsg) -> Vec<u8> {
    wire(&RelayMsg::Recv {
        src: worker(),
        packet: &msg.encode(),
    })
}

/// Each `PEER_PING` sent inside a `SEND`: relay, `t`.
pub(super) fn pings(actions: &[Action]) -> Vec<(SocketAddr, u64)> {
    sent(actions)
        .filter_map(|(to, bytes)| match decode(bytes) {
            Ok(RelayMsg::Send { packet, .. }) => match PeerMsg::decode(packet)? {
                PeerMsg::Ping(t) => Some((to, t)),
                PeerMsg::Pong(_) => None,
            },
            _ => None,
        })
        .collect()
}

/// Each `REGISTER` sent: relay, nonce, cookie.
pub(super) fn registers(actions: &[Action]) -> Vec<(SocketAddr, [u8; 16], [u8; 16])> {
    sent(actions)
        .filter_map(|(to, bytes)| match decode(bytes) {
            Ok(RelayMsg::Register { nonce, cookie, .. }) => Some((to, nonce, cookie)),
            _ => None,
        })
        .collect()
}

fn sent(actions: &[Action]) -> impl Iterator<Item = (SocketAddr, &[u8])> {
    actions.iter().filter_map(|a| match a {
        Action::Send { to, bytes } => Some((*to, bytes.as_slice())),
        Action::Status(_) => None,
    })
}

pub(super) fn statuses(actions: &[Action]) -> Vec<Status> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Status(s) => Some(*s),
            Action::Send { .. } => None,
        })
        .collect()
}

/// `Status` as (via, poke) for the worker: where it goes, and switches.
pub(super) fn routes(actions: &[Action]) -> Vec<(SocketAddr, bool)> {
    statuses(actions)
        .iter()
        .filter(|s| s.peer == worker())
        .map(|s| (s.via, s.poke))
        .collect()
}

/// `Status` as (healthy, poke) for the worker.
pub(super) fn health(actions: &[Action]) -> Vec<(bool, bool)> {
    statuses(actions)
        .iter()
        .filter(|s| s.peer == worker())
        .map(|s| (s.healthy, s.poke))
        .collect()
}

/// The worker answers a `PEER_PING` after this many ms (11-recovery-scenarios.md ›
/// Assumptions: deck–worker 60 ms).
pub(super) const PING_RTT: i64 = 60;

/// The network of [`Sim::run`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Net {
    /// Every `PEER_PING` is answered.
    Up,
    /// Nothing is answered.
    Down,
    /// Every send to `R` fails with `unreachable`.
    Fail,
}

/// One node's core, fed by hand.
pub(super) struct Sim {
    pub(super) core: NetCore,
    /// The wall clock runs this far ahead of the monotonic one: a sleep (rule 9).
    pub(super) skew_ms: u64,
    /// The time of the last event.
    pub(super) now: Duration,
}

impl Sim {
    /// A core with home relay `R`, pinned, and seeded nonces.
    pub(super) fn new() -> Self {
        Self::with_seed(3)
    }

    pub(super) fn with_seed(seed: u8) -> Self {
        let home = HomeRelay::new(r(), id(100));
        let core = NetCore::new(Arc::new(key(2)), Some(home), Nonces::seeded([seed; 32]));
        Self {
            core,
            skew_ms: 0,
            now: Duration::ZERO,
        }
    }

    pub(super) fn at(&mut self, ms: i64, event: Event<'_>) -> Step {
        self.at_time(t(ms), event)
    }

    pub(super) fn at_time(&mut self, now: Duration, event: Event<'_>) -> Step {
        self.now = now;
        let wall = WALL0 + u64::try_from(now.as_millis()).expect("ms fit") + self.skew_ms;
        self.core.handle(now, wall, event)
    }

    pub(super) fn tick(&mut self, ms: i64) -> Vec<Action> {
        self.at(ms, Event::Tick).actions
    }

    pub(super) fn from(&mut self, ms: i64, relay: SocketAddr, bytes: &[u8]) -> Step {
        self.at(ms, Event::Recv { from: relay, bytes })
    }

    pub(super) fn changed(&mut self, ms: i64) -> Vec<Action> {
        self.at(ms, Event::NetworkChanged).actions
    }

    pub(super) fn failed(&mut self, ms: i64, to: SocketAddr) -> Vec<Action> {
        let kind = FailKind::Unreachable;
        self.at(ms, Event::SendFailed { to, kind }).actions
    }

    /// Registers at `R` by `ms`: the first `REGISTER` and its `REG_OK`.
    pub(super) fn registered(&mut self, ms: i64) {
        let regs = registers(&self.tick(ms));
        let (to, nonce, _) = regs[0];
        assert_eq!(to, r());
        self.from(ms, r(), &reg_ok(nonce, 4000, 1));
        assert!(self.core.relays.home().unwrap().client.is_registered());
    }

    /// Registered at `R` by `last_rx` − 4000; a connection routed the worker through it
    /// then, and it was heard at `last_rx`. Its path is new: no ping went out yet.
    pub(super) fn linked(last_rx: i64) -> Self {
        let mut s = Self::new();
        s.registered(last_rx - 4000);
        s.core.route(t(last_rx - 4000), worker(), r());
        s.from(last_rx, r(), &recv(worker()));
        s
    }

    /// The worker routed through `R` at `start`, so the deck ticks at `start` + k·1000.
    /// The network works until `until`: each `PEER_PING` gets its `PEER_PONG` after
    /// [`PING_RTT`] ms.
    pub(super) fn up(start: i64, until: i64) -> Self {
        let mut s = Self::new();
        s.registered(start - 1000);
        s.core.route(t(start), worker(), r());
        s.run(until, Net::Up);
        s
    }

    /// Feeds the `PEER_PONG` of each `PEER_PING` in `actions` [`PING_RTT`] ms after `ms`.
    pub(super) fn answer(&mut self, ms: i64, actions: &[Action]) -> Vec<Action> {
        let mut out = Vec::new();
        for (via, t) in pings(actions) {
            out.extend(
                self.from(ms + PING_RTT, via, &recv_peer(PeerMsg::Pong(t)))
                    .actions,
            );
        }
        out
    }

    /// Ticks at every deadline until `ms`, the network as `net` says. Returns every action
    /// with its time.
    pub(super) fn run(&mut self, ms: i64, net: Net) -> Vec<(Duration, Action)> {
        let mut log = Vec::new();
        let mut last = None;
        while let Some(d) = self.core.deadline().filter(|d| *d < t(ms)) {
            assert!(
                last.is_none_or(|l| d > l),
                "the deadline {d:?} does not move"
            );
            last = Some(d);
            // An overdue deadline fires now, as in the owner loop.
            let d = d.max(self.now);
            let acts = self.at_time(d, Event::Tick).actions;
            let at = i64::try_from(d.as_millis()).expect("ms fit") - T0;
            if net == Net::Up && at + PING_RTT < ms {
                self.answer(at, &acts);
            }
            for a in acts {
                if net == Net::Fail && matches!(&a, Action::Send { to, .. } if *to == r()) {
                    let kind = FailKind::Unreachable;
                    self.at_time(d, Event::SendFailed { to: r(), kind });
                }
                log.push((d, a));
            }
        }
        log
    }

    /// The nonce of the home registration's last `REGISTER`, from `actions`.
    pub(super) fn last_nonce(actions: &[Action]) -> [u8; 16] {
        registers(actions).last().expect("a REGISTER").1
    }
}

/// The module imports no I/O and reads no clock (10-netcore.md › Placement).
#[test]
fn netcore_has_no_io_imports() {
    let sources = [
        ("netcore.rs", include_str!("../netcore.rs")),
        ("relays.rs", include_str!("relays.rs")),
        ("round.rs", include_str!("round.rs")),
        ("path.rs", include_str!("path.rs")),
        ("peer.rs", include_str!("peer.rs")),
        ("nonce.rs", include_str!("nonce.rs")),
        ("config.rs", include_str!("config.rs")),
    ];
    let banned = [
        "tokio",
        "quinn",
        "std::net::UdpSocket",
        "Instant::now",
        "SystemTime::now",
    ];
    for (file, src) in sources {
        for word in banned {
            assert!(!src.contains(word), "case={file}: names {word}");
        }
    }
}

/// Invariant 1: a send error is loss. `other` changes nothing; `unreachable` opens one
/// round and keeps the token.
#[test]
fn a_send_failure_is_a_loss_not_an_error() {
    let mut s = Sim::linked(-1000);
    let other = s.at(
        0,
        Event::SendFailed {
            to: r(),
            kind: FailKind::Other,
        },
    );
    assert!(other.actions.is_empty(), "other: nothing");
    let acts = s.failed(1, r());
    assert_eq!(registers(&acts).len(), 1, "unreachable: one REGISTER");
    assert!(statuses(&acts).is_empty(), "the peer is not touched");
    let mut out = Vec::new();
    assert_eq!(
        s.core.wrap_send(worker(), &[0x40], &mut out),
        Some(r()),
        "token kept"
    );
    assert_eq!(
        FailKind::of(std::io::ErrorKind::NetworkDown),
        FailKind::Unreachable
    );
    assert_eq!(
        FailKind::of(std::io::ErrorKind::OutOfMemory),
        FailKind::Other
    );
}

/// Invariant 2.
#[test]
fn network_change_reregisters_every_relay_at_once() {
    let mut s = Sim::linked(-1000);
    s.core.acquire(x(), id(101)).unwrap();
    let regs = registers(&s.tick(-900));
    s.from(-900, x(), &reg_ok(regs[0].1, 4000, 2));
    let sent: Vec<_> = registers(&s.changed(0)).iter().map(|r| r.0).collect();
    assert_eq!(sent, [r(), x()], "one REGISTER per registration, same step");
}

/// Invariant 2, rule 13 exception.
#[test]
fn a_network_change_inside_a_fresh_round_sends_no_register() {
    let mut s = Sim::linked(-1000);
    assert_eq!(registers(&s.changed(0)).len(), 1);
    assert!(
        registers(&s.changed(500)).is_empty(),
        "coalesced: younger than REGISTER_FAST"
    );
    s.failed(600, r());
    assert_eq!(registers(&s.changed(700)).len(), 1, "the last one failed");
    assert_eq!(
        registers(&s.changed(1700)).len(),
        1,
        "older than REGISTER_FAST"
    );
}
