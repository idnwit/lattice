//! `LinkCore`: the link handshake, sessions, link peers and the dial flow
//! (16-link-handshake.md; 15-link.md › Link API; D64 step 3).
//!
//! Sans-IO: every call takes `now` (monotonic) and the core draws randomness from an injected
//! [`Entropy`]. Inert in production until D64 step 6: `Node` never routes a datagram to it.

#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

mod dial;
mod direct;
mod home;
mod inbound;
mod peers;
mod ping;
mod punch;
mod regs;
mod select;
mod timers;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_dial;
#[cfg(test)]
mod tests_direct;
#[cfg(test)]
mod tests_dos;
#[cfg(test)]
mod tests_guard;
#[cfg(test)]
mod tests_home;
#[cfg(test)]
mod tests_life;
#[cfg(test)]
mod tests_ping;
#[cfg(test)]
mod tests_scenarios;
#[cfg(test)]
mod tests_test_home;
#[cfg(test)]
mod views;

use crate::core::FailKind;
use crate::core::relay::{HomeRelay, RelayStatus, RelayTestError};
use budget::{Budget, Cookies};
use dial::{Attempt, Dial, Wait};
pub use direct::Direct;
use entropy::Draw;
pub use entropy::Entropy;
use lattice_key::{NodeId, NodeKey, X25519Secret};
use lattice_link_session::{budget, crypto, entropy, fair, noise, origin, session};
use lattice_relay_proto::{Datagram, LinkInit, LinkMsg, SessionIndex, classify};
use lattice_transport::{LinkStatus, PathKind, TransportError};
use noise::Hello;
use origin::{Origin, Path};
use peers::Peers;
use regs::Regs;
use session::Session;
use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

/// Trusted NodeIds at most, and `PeerAddr`s reserved for them (16-link-handshake.md,
/// rules 14, 32).
pub const MAX_TRUSTED: usize = 256;
/// A half-open session or an unanswered `INIT` lives this long (rule 19).
const REKEY_TIMEOUT: Duration = Duration::from_secs(5);
/// An `UNKNOWN_INDEX` starts no `INIT` within this of the last one (rule 23).
const INIT_QUIET: Duration = Duration::from_secs(1);
/// QUIC datagrams held behind `CONFIRM`s before the next `poll_transmit` (rule 20;
/// proposed): one per new session the caller sends on in one turn.
const HELD_MAX: usize = 8;

/// A wall clock jump this large ends old sessions (rule 26; 10-netcore.md, rule 9).
const WAKE_JUMP: Duration = Duration::from_secs(5);
/// Housekeeping step while anything lives: ages, expiries, rekeys.
const TICK: Duration = Duration::from_secs(1);
/// `240.0.0.0/4`, class E, never routed; `PeerAddr` `n` is `240.0.0.0 + n`, port 1 (rule 32).
const PEER_PREFIX: u32 = 0xF000_0000;
const PEER_PORT: u16 = 1;

/// A link peer's address, what QUIC sees (rule 32): `240.0.0.1` to `240.0.16.0`, port 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PeerAddr(u16);

impl PeerAddr {
    fn nth(n: u16) -> Self {
        Self(n)
    }

    fn number(self) -> u16 {
        self.0
    }

    /// The socket address QUIC uses.
    pub fn addr(self) -> SocketAddr {
        let ip = Ipv4Addr::from(PEER_PREFIX | u32::from(self.0));
        SocketAddr::new(IpAddr::V4(ip), PEER_PORT)
    }

    /// The `PeerAddr` behind a socket address QUIC names; v4-mapped accepted.
    pub fn of(addr: SocketAddr) -> Option<Self> {
        let IpAddr::V4(ip) = addr.ip().to_canonical() else {
            return None;
        };
        let n = u16::try_from(u32::from(ip).checked_sub(PEER_PREFIX)?).ok()?;
        let in_pool = (1..=crate::core::MAX_PEERS).contains(&usize::from(n));
        (addr.port() == PEER_PORT && in_pool).then_some(Self(n))
    }
}

/// One datagram to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transmit {
    to: SocketAddr,
    bytes: Vec<u8>,
}

impl Transmit {
    /// Where to send.
    pub fn to(&self) -> SocketAddr {
        self.to
    }

    /// The datagram.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// One input (15-link.md › Link API).
#[derive(Debug, Clone, Copy)]
pub enum Input<'a> {
    /// A datagram the socket read.
    Datagram {
        /// Its source.
        from: SocketAddr,
        /// The whole datagram.
        bytes: &'a [u8],
    },
    /// The deadline passed.
    Timer,
    /// An OS path change or a wake.
    NetworkChanged,
    /// A UDP send failed, other than `WouldBlock`.
    SendFailed {
        /// The send's destination.
        to: SocketAddr,
        /// The error's kind.
        kind: FailKind,
    },
}

/// A QUIC datagram from a link peer: `range` of the input datagram (rule 39).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    peer: PeerAddr,
    range: Range<usize>,
}

impl Delivery {
    /// The peer it came from.
    pub fn peer(&self) -> PeerAddr {
        self.peer
    }

    /// The QUIC packet within the input bytes.
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }
}

/// A caller's ticket; the answer names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct CallId(u64);

impl CallId {
    /// The ticket numbered `n`; the caller keeps them unique.
    pub fn new(n: u64) -> Self {
        Self(n)
    }
}

/// Why a [`LinkCore`] could not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
    /// The entropy source gave no random boot id (rule 7): a fixed one would repeat across
    /// starts and let an old boot's `INIT`s pass the replay check (rule 18).
    Entropy,
}

impl LinkError {
    /// Stable code for logs and the UI.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Entropy => "link.entropy",
        }
    }
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Entropy => f.write_str("no OS randomness for the link's boot id"),
        }
    }
}

impl std::error::Error for LinkError {}

/// A `LinkHandle` request (15-link.md › Handle); step 3 has these two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkCall {
    /// Reach `node` at a contact's resolved `host:port`, with the host's pin for it
    /// (rules 42–50).
    Reach {
        /// The contact's NodeId.
        node: NodeId,
        /// The contact's `host:port`, resolved.
        addr: SocketAddr,
        /// The relay id the host pinned for `addr`, if any.
        pin: Option<NodeId>,
    },
    /// Replace the trusted set (rules 14, 32).
    Trust(Vec<NodeId>),
    /// Register at this relay from now on, or at none (specs/10-settings.md, rules 29a,
    /// 35; 15-link.md › Handle).
    SetHome(Option<HomeRelay>),
    /// Test the home relay now: the RTT of its next answer (specs/02-connectivity.md,
    /// rule 28).
    TestHome,
    /// Turn direct paths on or off (13-path-control.md, rule 37).
    SetDirect(Direct),
}

/// What a dial reached (rules 45–46).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reached {
    peer: PeerAddr,
    relay_id: Option<NodeId>,
    kind: PathKind,
}

impl Reached {
    /// The peer's address.
    pub fn peer(&self) -> PeerAddr {
        self.peer
    }

    /// The relay id a `COOKIE` taught for an unpinned `host:port`; the host decides whether
    /// to pin it (rule 46).
    pub fn relay_id(&self) -> Option<NodeId> {
        self.relay_id
    }

    /// The path the session took. [`PathKind::Direct`] means the node answered at
    /// `host:port` itself: a pin for it is wrong (rule 45).
    pub fn kind(&self) -> PathKind {
        self.kind
    }
}

/// Whether [`LinkCall::Trust`] replaced the set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trusted {
    /// The new set is in force.
    Replaced,
    /// More than [`MAX_TRUSTED`] NodeIds: the previous set stays.
    OverCap,
}

/// The answer to a [`LinkCall`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkReply {
    /// The end of a [`LinkCall::Reach`].
    Reached(Result<Reached, TransportError>),
    /// The end of a [`LinkCall::Trust`].
    Trusted(Trusted),
    /// The end of a [`LinkCall::SetHome`]: the statuses show it.
    HomeSet,
    /// The end of a [`LinkCall::TestHome`]: the RTT, or why none.
    Tested(Result<Duration, RelayTestError>),
    /// The end of a [`LinkCall::SetDirect`].
    DirectSet,
}

/// One output (15-link.md › Link API).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkOutput {
    /// A peer's status; `poke` after a completed handshake (rule 27).
    Status {
        /// The peer.
        peer: PeerAddr,
        /// Its path and health.
        status: LinkStatus,
        /// Ping each connection to it.
        poke: bool,
    },
    /// The answer to [`LinkCore::session`].
    Session {
        /// The call.
        call: CallId,
        /// The peer's address, or why not.
        result: Result<PeerAddr, TransportError>,
    },
    /// The answer to [`LinkCore::command`].
    Reply {
        /// The call.
        call: CallId,
        /// The answer.
        reply: LinkReply,
    },
    /// Every registration's status, the home relay first when there is one
    /// ([`RelayStatus::is_home`]), after a change (specs/02-connectivity.md, Relay status).
    Relays(Vec<RelayStatus>),
}

/// A local session index in use: an unanswered `INIT` or a session (rule 8).
enum Slot {
    Pending(Box<Pending>),
    Session(Box<Session>),
}

/// An `INIT` we sent, waiting for its `RESP` (rules 20, 28).
struct Pending {
    hs: noise::HandshakeState,
    node: NodeId,
    responder: [u8; 32],
    path: Path,
    mac1: [u8; 16],
    sent: Duration,
    /// Resent at once after a `COOKIE_REPLY`; another one only stores the cookie (rule 15).
    after_cookie: bool,
}

/// Counts of the expensive steps, for the DoS invariants (16-link-handshake.md › Invariants 2).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Work {
    /// Noise X25519 operations started for `INIT`s we answer (4 each, rule 14).
    pub(crate) dh: u64,
    /// `tag` checks (rule 14).
    pub(crate) tags: u64,
    /// `INIT`s that took the trusted share (rule 14).
    pub(crate) trusted: u64,
}

/// The sans-IO link core of one node (15-link.md › Link API). One caller, `&mut self`.
pub struct LinkCore {
    key: Arc<NodeKey>,
    secret: X25519Secret,
    public: [u8; 32],
    mac1_key: [u8; 32],
    draw: Draw,
    boot: u64,
    counter: u32,
    /// The random base of `PING` stamps (13-path-control.md, rule 1).
    ping_base: u64,
    regs: Regs,
    /// The relay statuses the last [`LinkOutput::Relays`] said.
    relays_shown: Vec<RelayStatus>,
    slots: BTreeMap<SessionIndex, Slot>,
    peers: Peers,
    budget: Budget,
    /// Proven `INIT`s waiting for their slot (rules 14, 17).
    proven: fair::Fair<(Origin, LinkInit)>,
    cookies: Cookies,
    /// Cookies a responder gave us, per path, with when (rule 15).
    given: BTreeMap<Path, ([u8; 16], Duration)>,
    attempts: BTreeMap<NodeId, Attempt>,
    dials: Vec<Dial>,
    waits: Vec<Wait>,
    /// The clocks of the last input, for wakes (rule 26) and probe timestamps.
    last: Option<(Duration, u64)>,
    next_tick: Option<Duration>,
    /// QUIC datagrams held behind their `CONFIRM`s, at most [`HELD_MAX`] (rule 20).
    held: VecDeque<Transmit>,
    transmits: VecDeque<Transmit>,
    outputs: VecDeque<LinkOutput>,
    work: Work,
    /// The socket's LAN addresses (13-path-control.md, rule 26).
    lan: Vec<SocketAddr>,
    /// The `seq` of our last new candidate list (13-path-control.md, rule 33).
    cand_seq: u64,
    /// Relay tests waiting for the home relay's answer (specs/02-connectivity.md, rule 28).
    home_tests: Vec<home::HomeTest>,
    /// Direct paths on or off (13-path-control.md, rule 37).
    direct: Direct,
    /// Every record sealed, with its peer (tests read the plaintext).
    #[cfg(test)]
    sealed: Vec<(NodeId, lattice_relay_proto::LinkRecord)>,
}

impl LinkCore {
    /// [`Self::new`] on the OS CSPRNG behind `fill`, so the caller need not name the session
    /// crate's [`Entropy`] (`quic` links `net/link` only).
    ///
    /// # Errors
    ///
    /// [`LinkError::Entropy`] when `fill` gives no boot id (rule 7).
    pub fn with_os(
        key: Arc<NodeKey>,
        home: Option<HomeRelay>,
        fill: fn(&mut [u8]) -> bool,
    ) -> Result<Self, LinkError> {
        Self::new(key, home, Entropy::Os(fill))
    }

    /// [`Self::new`] on seeded draws: the same seed, the same core (tests).
    ///
    /// # Errors
    ///
    /// Never in practice: a seed always gives a boot id.
    pub fn with_seed(
        key: Arc<NodeKey>,
        home: Option<HomeRelay>,
        seed: [u8; 32],
    ) -> Result<Self, LinkError> {
        Self::new(key, home, Entropy::Seeded(seed))
    }

    /// A core for `key`, registering at `home` (none in direct-only mode).
    ///
    /// # Errors
    ///
    /// [`LinkError::Entropy`] when `entropy` gives no boot id (rule 7).
    pub fn new(
        key: Arc<NodeKey>,
        home: Option<HomeRelay>,
        entropy: Entropy,
    ) -> Result<Self, LinkError> {
        let mut draw = Draw::new(entropy);
        let boot = draw
            .bytes()
            .map(u64::from_be_bytes)
            .ok_or(LinkError::Entropy)?;
        let ping_base = draw
            .bytes()
            .map(u64::from_be_bytes)
            .ok_or(LinkError::Entropy)?;
        let secret = key.x25519_secret();
        let public = key.node_id().x25519_public().unwrap_or_default();
        let regs = Regs::new(home);
        Ok(Self {
            mac1_key: crypto::mac1_key(&public),
            relays_shown: regs.statuses(),
            regs,
            ping_base,
            key,
            secret,
            public,
            draw,
            boot,
            counter: 0,
            slots: BTreeMap::new(),
            peers: Peers::default(),
            budget: Budget::default(),
            proven: fair::Fair::default(),
            cookies: Cookies::new(),
            given: BTreeMap::new(),
            attempts: BTreeMap::new(),
            dials: Vec::new(),
            waits: Vec::new(),
            last: None,
            next_tick: None,
            held: VecDeque::new(),
            transmits: VecDeque::new(),
            outputs: VecDeque::new(),
            work: Work::default(),
            lan: Vec::new(),
            cand_seq: 0,
            home_tests: Vec::new(),
            direct: Direct::On,
            #[cfg(test)]
            sealed: Vec::new(),
        })
    }

    /// Feeds one input at `now` and `wall` (UNIX ms). A QUIC datagram from a link peer comes
    /// back as a [`Delivery`] (rule 39).
    pub fn handle(&mut self, now: Duration, wall: u64, input: Input<'_>) -> Option<Delivery> {
        // Rule 26; 10-netcore.md, rule 9: a wake also runs the `NetworkChanged` rules.
        if self.woke(now, wall) {
            self.wake(now, wall);
            self.network_changed(now);
        }
        self.last = Some((now, wall));
        self.next_tick.get_or_insert(now);
        let delivery = match input {
            Input::Datagram { from, bytes } => self.datagram(now, from, bytes),
            Input::Timer => {
                self.tick(now);
                None
            }
            Input::NetworkChanged => {
                self.network_changed(now);
                None
            }
            Input::SendFailed { to, kind } => {
                self.regs.send_failed(now, to, kind);
                None
            }
        };
        self.drive_regs(now);
        self.publish_relays();
        delivery
    }

    /// Every registration's status, the home relay first when there is one.
    pub fn relay_statuses(&self) -> Vec<RelayStatus> {
        self.relays_shown.clone()
    }

    /// A [`LinkOutput::Relays`] when the statuses changed.
    pub(super) fn publish_relays(&mut self) {
        let now = self.regs.statuses();
        if now != self.relays_shown {
            self.relays_shown.clone_from(&now);
            self.outputs.push_back(LinkOutput::Relays(now));
        }
    }

    fn datagram(&mut self, now: Duration, from: SocketAddr, bytes: &[u8]) -> Option<Delivery> {
        match classify(bytes) {
            Datagram::Relay => self.relay_datagram(now, from, bytes),
            Datagram::Peer => {
                self.frame(now, Origin::direct(from), bytes);
                None
            }
            Datagram::Quic => self.admit_quic(now, Origin::direct(from), 0..bytes.len()),
            Datagram::Unknown => None,
        }
    }

    /// Rule 39: QUIC only from a path of a peer with a confirmed session; on a relay path
    /// only from a relay that is a path of that `src`.
    fn admit_quic(&self, now: Duration, origin: Origin, range: Range<usize>) -> Option<Delivery> {
        let peer = match origin.src() {
            Some(src) => self
                .peers
                .get(&src)
                .filter(|p| p.paths.contains(&origin.path()))?,
            None => self.peers.at_direct(origin.path()).map(|(_, p)| p)?,
        };
        let live = peer
            .sessions
            .iter()
            .any(|i| self.sending(i).is_some_and(|s| self.keys_live(now, s)));
        live.then_some(Delivery {
            peer: peer.addr,
            range,
        })
    }

    /// A link frame, `0x33`–`0x37` (16-link-handshake.md › Wire).
    fn frame(&mut self, now: Duration, origin: Origin, bytes: &[u8]) {
        match LinkMsg::decode(bytes) {
            Some(LinkMsg::Init(init)) => self.on_init(now, origin, &init),
            Some(LinkMsg::Resp(resp)) => self.on_resp(now, origin, &resp),
            Some(LinkMsg::CookieReply(reply)) => self.on_cookie_reply(now, &reply),
            Some(LinkMsg::Data(data)) => self.on_data(now, origin, &data),
            Some(LinkMsg::UnknownIndex(index)) => self.on_unknown_index(now, origin, index),
            None => {}
        }
    }

    /// Wraps a QUIC datagram for `peer` on its current path (rule 48: none before a
    /// session; 13-path-control.md, rule 21). The first one after an initiator's handshake
    /// goes right behind a `CONFIRM`: that `CONFIRM` is returned here and the QUIC datagram
    /// is the next [`LinkCore::poll_transmit`] (rule 20). QUIC never sees which path.
    pub fn send(&mut self, now: Duration, peer: PeerAddr, bytes: &[u8]) -> Option<Transmit> {
        let node = self.peers.node_at(peer)?;
        let index = self.send_index(now, &node)?;
        let path = self.current_path(&node)?;
        let quic = self.wrap(path, node, bytes.to_vec())?;
        let Some(Slot::Session(s)) = self.slots.get_mut(&index) else {
            return None;
        };
        let Some(confirm) = s.confirm_before_quic(now) else {
            return Some(quic);
        };
        if self.held.len() >= HELD_MAX {
            // Like a full socket buffer: the oldest is lost, and QUIC resends it.
            self.held.pop_front();
        }
        self.held.push_back(quic);
        self.wrap(path, node, confirm)
    }

    /// The next datagram the core wants sent: handshakes, cookie replies, `UNKNOWN_INDEX`,
    /// registrations and session records.
    pub fn poll_transmit(&mut self, _now: Duration) -> Option<Transmit> {
        self.held.pop_front().or_else(|| self.transmits.pop_front())
    }

    /// The next output.
    pub fn poll_output(&mut self) -> Option<LinkOutput> {
        self.outputs.pop_front()
    }

    /// A QUIC connection on `peer` is up (rule 33). The first one announces our candidates
    /// (13-path-control.md, rule 28).
    pub fn hold(&mut self, now: Duration, peer: PeerAddr) {
        let Some(node) = self.peers.node_at(peer) else {
            return;
        };
        let Some(p) = self.peers.get_mut(&node) else {
            return;
        };
        p.connections = p.connections.saturating_add(1);
        if p.connections == 1 {
            self.announce(now, node);
        }
    }

    /// A QUIC connection on `peer` is gone (rule 33). With the last one, punching stops
    /// (rule 38).
    pub fn release(&mut self, _now: Duration, peer: PeerAddr) {
        if let Some(p) = self.peer_at_mut(peer) {
            p.connections = p.connections.saturating_sub(1);
            if p.connections == 0 {
                p.punch.stop();
            }
        }
    }

    fn peer_at_mut(&mut self, peer: PeerAddr) -> Option<&mut peers::Peer> {
        let node = self.peers.node_at(peer)?;
        self.peers.get_mut(&node)
    }

    /// The NodeId behind `peer`.
    pub fn node_of(&self, peer: PeerAddr) -> Option<NodeId> {
        self.peers.node_at(peer)
    }

    /// Whether the NodeId behind `peer` is in the trusted set (15-link.md › Handle).
    pub fn trusted(&self, peer: PeerAddr) -> bool {
        self.node_of(peer)
            .is_some_and(|node| self.peers.is_trusted(&node))
    }

    /// When the core next needs [`Input::Timer`].
    pub fn deadline(&self) -> Option<Duration> {
        let regs = self.regs.deadline();
        let dials = self.dials.iter().map(Dial::deadline);
        let attempts = self.attempts.values().filter_map(Attempt::next);
        let tick = self.next_tick.filter(|_| self.busy());
        let confirms = self.slots.values().filter_map(|slot| match slot {
            Slot::Session(s) => s.confirm_at(),
            Slot::Pending(_) => None,
        });
        regs.into_iter()
            .chain(self.proven.deadline())
            .chain(dials)
            .chain(attempts)
            .chain(tick)
            .chain(confirms)
            .chain(self.punch_deadline())
            .chain(self.home_tests.iter().map(|t| t.until))
            .min()
    }

    fn busy(&self) -> bool {
        !self.slots.is_empty() || !self.dials.is_empty() || !self.waits.is_empty()
    }

    /// Our session index for a new slot: random, never one in use (rule 8).
    fn new_index(&mut self) -> Option<SessionIndex> {
        loop {
            let index = SessionIndex::from_bytes(self.draw.bytes()?);
            if !self.slots.contains_key(&index) {
                return Some(index);
            }
        }
    }

    /// The `INIT` payload of the next `INIT` (rules 7, 18, 28).
    fn next_hello(&mut self) -> Hello {
        self.counter = self.counter.wrapping_add(1);
        Hello::new(self.key.node_id(), self.boot, self.counter)
    }

    /// The session a confirmed `index` names, while it may send (rule 25).
    fn sending(&self, index: &SessionIndex) -> Option<&Session> {
        match self.slots.get(index)? {
            Slot::Session(s) if s.confirmed().is_some() => Some(s),
            Slot::Session(_) | Slot::Pending(_) => None,
        }
    }

    /// Wraps `bytes` for `path`: raw, or in a `SEND` while the relay registration holds a
    /// token (rule 47).
    fn wrap(&self, path: Path, node: NodeId, bytes: Vec<u8>) -> Option<Transmit> {
        match path {
            // 13-path-control.md, rule 37: nothing goes out on a direct path while off.
            Path::Direct(_) if self.direct_off() => None,
            Path::Direct(to) => Some(Transmit { to, bytes }),
            Path::Relay(relay) => self.regs.wrap(relay, node, &bytes),
        }
    }

    /// Queues `bytes` for `path`; dropped when the path cannot send now.
    fn push(&mut self, path: Path, node: NodeId, bytes: Vec<u8>) {
        if let Some(t) = self.wrap(path, node, bytes) {
            self.transmits.push_back(t);
        }
    }

    /// Queues a raw reply to `origin`: a relay path wraps it in a `SEND` to the `RECV` `src`.
    fn reply(&mut self, origin: Origin, msg: &LinkMsg<'_>) {
        let mut bytes = Vec::new();
        msg.encode(&mut bytes);
        match (origin.path(), origin.src()) {
            (Path::Direct(_), _) if self.direct_off() => {}
            (Path::Direct(to), _) => self.transmits.push_back(Transmit { to, bytes }),
            (Path::Relay(_), Some(src)) => self.push(origin.path(), src, bytes),
            (Path::Relay(_), None) => {}
        }
    }

    /// The wall clock estimate at `now`, UNIX ms.
    fn wall_at(&self, now: Duration) -> u64 {
        self.last.map_or(0, |(then, wall)| {
            let ms = u64::try_from(now.saturating_sub(then).as_millis()).unwrap_or(u64::MAX);
            wall.saturating_add(ms)
        })
    }

    /// Rule 26: the wall clock ran [`WAKE_JUMP`] ahead of `now` since the last input.
    fn woke(&self, now: Duration, wall: u64) -> bool {
        self.last.is_some_and(|(then, last_wall)| {
            let mono = now.saturating_sub(then);
            let jump = Duration::from_millis(wall.saturating_sub(last_wall));
            jump.saturating_sub(mono) >= WAKE_JUMP
        })
    }
}

#[cfg(any(test, feature = "harness"))]
impl LinkCore {
    /// Test view: the `PeerAddr` of `node`, if it is a link peer.
    pub fn peer_of(&self, node: &NodeId) -> Option<PeerAddr> {
        self.peers.get(node).map(|p| p.addr)
    }

    /// Test view: whether a QUIC connection holds `peer` (rule 33), so its `PeerAddr` is
    /// never recycled.
    pub fn holds(&self, peer: PeerAddr) -> bool {
        self.peers
            .node_at(peer)
            .and_then(|node| self.peers.get(&node))
            .is_some_and(|p| p.connections > 0)
    }
}
