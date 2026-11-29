//! `NetCore` invariant tests (10-netcore.md › Invariants): timestamped events in, actions
//! and state out. No network is simulated. Shared helpers for the other test modules.

use super::*;
use lattice_key::SecretKeyBytes;
use lattice_relay_proto::{ObservedAddr, RelayMsg, Token, decode, encode};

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

/// Each `REGISTER` sent: relay, nonce, cookie.
pub(super) fn registers(actions: &[Action]) -> Vec<(SocketAddr, [u8; 16], [u8; 16])> {
    sent(actions)
        .filter_map(|(to, bytes)| match decode(bytes) {
            Ok(RelayMsg::Register { nonce, cookie, .. }) => Some((to, nonce, cookie)),
            _ => None,
        })
        .collect()
}

/// Each `KEEPALIVE` sent, by relay.
pub(super) fn keepalives(actions: &[Action]) -> Vec<SocketAddr> {
    sent(actions)
        .filter(|(_, bytes)| matches!(decode(bytes), Ok(RelayMsg::Keepalive { .. })))
        .map(|(to, _)| to)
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

/// `Status` as (healthy, poke) for the worker.
pub(super) fn health(actions: &[Action]) -> Vec<(bool, bool)> {
    statuses(actions)
        .iter()
        .filter(|s| s.peer == worker())
        .map(|s| (s.healthy, s.poke))
        .collect()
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

    pub(super) fn tick(&mut self, ms: i64, sent: &[NodeId]) -> Vec<Action> {
        self.at(ms, Event::Tick { sent }).actions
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
        let regs = registers(&self.tick(ms, &[]));
        let (to, nonce, _) = regs[0];
        assert_eq!(to, r());
        self.from(ms, r(), &reg_ok(nonce, 4000, 1));
        assert!(self.core.relays.home().unwrap().client.is_registered());
    }

    /// Registered at `R` by `last_rx` − 4000; a connection routed the worker through it,
    /// and it was heard at `last_rx`.
    pub(super) fn linked(last_rx: i64) -> Self {
        let mut s = Self::new();
        s.registered(last_rx - 4000);
        s.core.route(t(last_rx - 4000), worker(), r());
        s.from(last_rx, r(), &recv(worker()));
        s
    }

    /// Ticks at every deadline until `ms`. With `fail`, every send to `R` fails with
    /// `unreachable` at once. Returns every action with its time.
    pub(super) fn run_until(&mut self, ms: i64, fail: bool) -> Vec<(Duration, Action)> {
        let mut log = Vec::new();
        let mut last = None;
        while let Some(d) = self.core.deadline().filter(|d| *d < t(ms)) {
            assert!(
                last.is_none_or(|l| d > l),
                "the deadline {d:?} does not move"
            );
            last = Some(d);
            let acts = self.at_time(d, Event::Tick { sent: &[] }).actions;
            for a in acts {
                if fail && matches!(&a, Action::Send { to, .. } if *to == r()) {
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
        ("stall.rs", include_str!("stall.rs")),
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
    let regs = registers(&s.tick(-900, &[]));
    s.from(-900, x(), &reg_ok(regs[0].1, 4000, 2));
    let sent: Vec<_> = registers(&s.changed(0)).iter().map(|r| r.0).collect();
    assert_eq!(sent, [r(), x()], "one REGISTER per registration, same step");
}

/// Invariant 2, rule 13 exception.
#[test]
fn a_network_change_inside_a_fresh_round_sends_nothing() {
    let mut s = Sim::linked(-1000);
    assert_eq!(registers(&s.changed(0)).len(), 1);
    assert!(
        s.changed(500).is_empty(),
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

/// Invariant 5: a wall-clock jump on any event, or a late tick, is a network change.
#[test]
fn wake_marks_every_registration_suspect() {
    let mut s = Sim::linked(-1000);
    s.core.acquire(x(), id(101)).unwrap();
    s.tick(-900, &[]);
    s.skew_ms = 600_000;
    let regs = registers(&s.tick(-800, &[]));
    assert_eq!(regs.iter().filter(|g| g.0 == r()).count(), 1, "home");
    assert_eq!(regs.iter().filter(|g| g.0 == x()).count(), 1, "extra");
}

#[test]
fn a_wake_seen_on_a_recv_counts() {
    let mut s = Sim::linked(-1000);
    s.skew_ms = 10_000;
    let step = s.from(0, r(), &recv(worker()));
    assert!(step.packet.is_some());
    assert_eq!(registers(&step.actions).len(), 1);
}

#[test]
fn a_late_tick_is_a_wake() {
    let mut s = Sim::linked(-1000);
    let due = s.core.deadline().unwrap();
    let late = due + WAKE_JUMP;
    let acts = s.at_time(late, Event::Tick { sent: &[] }).actions;
    assert_eq!(registers(&acts).len(), 1, "a suspended process woke");
    let mut s = Sim::linked(-1000);
    let due = s.core.deadline().unwrap();
    let acts = s.at_time(
        due + WAKE_JUMP - Duration::from_millis(1),
        Event::Tick { sent: &[] },
    );
    assert!(
        registers(&acts.actions).is_empty(),
        "late, but not by WAKE_JUMP"
    );
}
