use super::invite::{OpenInvite, Outbound};
use crate::HybridOutput;
use crate::measure::ChainMeas;
use bytes::Bytes;
use lattice_identity::NodeKey;
use lattice_link_contract::{Chain, NodeId, PeerState, dedupe_chains};
use lattice_link_crypto::{ControlSession, Entropy, Hello, InitiatorHandshake, NoiseControl};
use lattice_relay_proto::{BoxedRelaySigner, RelayRegistration, WorkerTag};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

pub(crate) const MAX_OUTPUTS: usize = 256;

pub(crate) const HANDSHAKE_RETRY: Duration = Duration::from_millis(250);
pub(crate) const MAX_HANDSHAKE_ATTEMPTS: usize = 5;
/// Pause between initiation stints to a peer with supplied chains (CX-81).
pub(crate) const REDIAL_INTERVAL: Duration = Duration::from_secs(5);
pub(crate) const MAX_HALF_OPEN: usize = 256;
pub(crate) const UNKNOWN_INDEX_EVERY: u64 = 8;
pub(crate) const MAX_UNKNOWN_ROUTES: usize = 256;
pub(crate) const INIT_WINDOW: Duration = Duration::from_secs(1);
pub(crate) const MAX_INITS_PER_WINDOW: usize = 8;
pub(crate) const MAX_INIT_SOURCES: usize = 64;
/// Bounded CONFIRM retransmission budget per session (H1): one initial send
/// plus at most this many ping-cadence retransmits while the peer's own
/// CONFIRM is outstanding. Sized one interval beyond `LOST_TIMEOUT`; a peer
/// that never confirms is declared lost before the budget runs out, and any
/// later fresh-initiation trigger re-handshakes instead.
pub(crate) const MAX_CONFIRM_RESENDS: u32 = 16;
/// Bounded fresh-initiation restarts after malformed or forged RESP frames
/// consumed the Noise handshake (CX-45). Reset when a session installs or
/// the network changes; a persistent forger cannot cause unbounded Noise
/// work because further restarts wait for a real CX-57 trigger.
pub(crate) const MAX_RESP_RESTARTS: u32 = 4;
/// An unknown-index echo source not seen for this long is evicted, so the
/// bounded echo table cannot be permanently filled by one-off sources.
pub(crate) const UNKNOWN_INDEX_TTL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Route {
    /// A UDP endpoint of the peer itself.
    Direct(SocketAddr),
    /// Through one relay (CX-72).
    Relay(RelayRoute),
}

/// How one relay names the far side of a relayed datagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct RelayRoute {
    pub(crate) relay: SocketAddr,
    pub(crate) end: RelayEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum RelayEnd {
    /// We are the client of the worker with this tag.
    Worker(WorkerTag),
    /// We are the registered worker and the peer is the client here.
    Client(SocketAddr),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct InitRate {
    pub(crate) window_start: Duration,
    pub(crate) count: usize,
    /// The source belongs to a pinned peer, so floods never evict it (CX-79).
    pub(crate) known: bool,
}

/// One confirmed Noise control session and the route it was established on.
/// The route is bootstrap evidence, not path selection: records of the
/// session are accepted on every installed chain of the peer, and outbound
/// payload follows the RTT-selected chain.
pub(crate) struct SessionState {
    pub(crate) session: ControlSession,
    pub(crate) route: Route,
    pub(crate) peer_confirmed: bool,
    /// CONFIRM retransmits already sent for this session (H1); the counter
    /// caps the per-session budget at `MAX_CONFIRM_RESENDS`.
    pub(crate) confirm_resends: u32,
    /// Next monotonic time an unconfirmed session may retransmit its CONFIRM
    /// on the ping cadence.
    pub(crate) next_confirm: Duration,
}

impl fmt::Debug for SessionState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionState")
            .field("session_index", &self.session.session_index())
            .field("route", &self.route)
            .field("peer_confirmed", &self.peer_confirmed)
            .finish_non_exhaustive()
    }
}

pub(crate) struct Initiating {
    /// Whether the frame carries the pairing proof.
    pub(crate) pairing: bool,
    pub(crate) handshake: InitiatorHandshake,
    pub(crate) frame: Bytes,
    pub(crate) chain: Chain,
    /// Deterministic failover ordering snapshot: the viable chains at
    /// initiation start, external first then learned (CX-47). When one chain
    /// exhausts its bounded retry budget the next viable chain is tried.
    pub(crate) queue: Vec<Chain>,
    pub(crate) attempts: usize,
    pub(crate) next_retry: Duration,
}

impl fmt::Debug for Initiating {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Initiating")
            .field("chain", &self.chain)
            .field("attempts", &self.attempts)
            .field("next_retry", &self.next_retry)
            .finish_non_exhaustive()
    }
}

/// Runtime state installed for one peer.
#[derive(Debug)]
pub(crate) struct PeerEntry {
    /// Externally supplied chain set, deduplicated at install time (CX-29).
    pub(crate) chains: Vec<Chain>,
    /// Runtime-learned chains layered over the external set (CX-47). Most
    /// entries come from authenticated addr-exchange and are replaced
    /// wholesale by each record; authenticated INIT arrival routes are
    /// runtime routing evidence in the same bounded set. Never erased by
    /// external `add_chains` replacement.
    pub(crate) learned: Vec<Chain>,
    /// Last published connection state.
    pub(crate) state: PeerState,
    pub(crate) session: Option<SessionState>,
    pub(crate) initiating: Option<Initiating>,
    pub(crate) previous_index: u32,
    pub(crate) newest_hello: Option<Hello>,
    pub(crate) pairing: Option<Outbound>,
    pub(crate) replay_init: Option<(Bytes, Bytes, Bytes)>,
    /// Per-chain ping/RTT/liveness measurement, keyed by installed chain.
    pub(crate) meas: BTreeMap<Chain, ChainMeas>,
    /// Selected outbound chain, if any candidate is up or usable.
    pub(crate) selected: Option<Chain>,
    /// Monotonic time of the last selection change (holddown clock, CX-21).
    pub(crate) last_switch: Duration,
    /// Last time any authenticated control record arrived on any chain (CX-9).
    pub(crate) last_confirmed: Option<Duration>,
    /// Monotonic time the current unconfirmed connecting stint started.
    pub(crate) connecting_since: Duration,
    /// Direct chains proven up in the current session. A chain leaving this
    /// set — a previously-up direct death — re-dirties addr-exchange (CX-24).
    pub(crate) direct_ups: BTreeSet<Chain>,
    /// Whether the own-chains set changed since the last addr-exchange send
    /// to this peer (CX-24 re-send trigger).
    pub(crate) addr_dirty: bool,
    /// Next monotonic time an addr-exchange may be sent on the ping cadence.
    pub(crate) next_addr_send: Duration,
    /// Consecutive RESP failures that consumed the Noise handshake (CX-45).
    /// Each one schedules a bounded fresh initiation with a new session
    /// index; reset when a session installs or the network changes.
    pub(crate) resp_failures: u32,
    /// Monotonic time a fresh initiation may start after a RESP failure, if
    /// one is scheduled.
    pub(crate) retry_init_at: Option<Duration>,
    /// Relay and client address the peer last reached us from (CX-78).
    pub(crate) client_route: Option<(SocketAddr, SocketAddr)>,
    /// Counter of the newest record that arrived through a relay.
    pub(crate) relay_counter: u64,
    /// Earliest time of the next periodic initiation stint (CX-81).
    pub(crate) next_initiation: Duration,
}

impl PeerEntry {
    pub(crate) fn lost(now: Duration) -> Self {
        Self {
            chains: Vec::new(),
            learned: Vec::new(),
            state: PeerState::Lost,
            session: None,
            initiating: None,
            previous_index: 0,
            newest_hello: None,
            pairing: None,
            replay_init: None,
            meas: BTreeMap::new(),
            selected: None,
            last_switch: Duration::ZERO,
            last_confirmed: None,
            connecting_since: now,
            direct_ups: BTreeSet::new(),
            addr_dirty: false,
            next_addr_send: Duration::ZERO,
            resp_failures: 0,
            retry_init_at: None,
            client_route: None,
            relay_counter: 0,
            next_initiation: Duration::ZERO,
        }
    }

    /// Whether the installed session still blocks a fresh initiation
    /// (CX-57, CX-69). A live session blocks while the peer is not declared
    /// lost and its last authenticated control record is fresher than
    /// `SESSION_STALE`; with no confirmed record yet, the connecting clock
    /// is the staleness reference. Past the boundary a rebooted peer that
    /// forgot its keys can be re-established without waiting for
    /// `LOST_TIMEOUT`; the stale session keeps serving pings until the new
    /// handshake replaces it.
    pub(crate) fn session_blocks_initiation(&self, now: Duration) -> bool {
        if self.session.is_none() || self.state == PeerState::Lost || self.proof_unanswered() {
            return false;
        }
        let reference = self.last_confirmed.unwrap_or(self.connecting_since);
        now.saturating_sub(reference) < crate::config::SESSION_STALE
    }

    /// The deadline one pending RESP-failure restart still owes, if any.
    /// While a fresh session still blocks admission the restart is deferred
    /// to the staleness boundary: firing earlier would be inadmissible, and
    /// a permanently-past deadline would busy-fire the owner (CX-57, CX-69).
    pub(crate) fn restart_deadline(&self, now: Duration) -> Option<Duration> {
        let at = self.retry_init_at?;
        if self.initiating.is_some() {
            return None;
        }
        if self.session_blocks_initiation(now) {
            let reference = self.last_confirmed.unwrap_or(self.connecting_since);
            return Some(at.max(reference.saturating_add(crate::config::SESSION_STALE)));
        }
        Some(at)
    }

    /// The chains this node may start a session over (CX-25).
    pub(crate) fn dial_chains(&self) -> Vec<Chain> {
        dedupe_chains(
            self.chains
                .iter()
                .copied()
                .chain(self.learned.iter().copied()),
        )
    }

    /// The effective chain set traffic may use: the dial chains, externally
    /// supplied first, plus the relay and the direct candidate of a client that
    /// reached us through a relay (CX-30). Deduplicated by endpoint elements
    /// including the relay marker (CX-29, CX-47).
    pub(crate) fn effective_chains(&self) -> Vec<Chain> {
        let client = self
            .client_route
            .into_iter()
            .flat_map(|(relay, client)| [Chain::relayed(relay), Chain::direct(client)]);
        dedupe_chains(self.dial_chains().into_iter().chain(client))
    }

    /// When the next periodic initiation stint is due (CX-69, CX-81). Only
    /// supplied chains count: a peer we merely learned about is not redialed.
    pub(crate) fn redial_deadline(&self) -> Option<Duration> {
        if self.chains.is_empty() || self.initiating.is_some() {
            return None;
        }
        let at = self.next_initiation;
        if self.session.is_none() || self.state == PeerState::Lost || self.proof_unanswered() {
            return Some(at);
        }
        let reference = self.last_confirmed.unwrap_or(self.connecting_since);
        Some(at.max(reference.saturating_add(crate::config::SESSION_STALE)))
    }

    /// Drops all measurement and selection state derived from a session.
    /// Called whenever the control session is cleared or replaced: liveness
    /// evidence is session-scoped because only authenticated records create it.
    pub(crate) fn reset_liveness(&mut self, now: Duration) {
        self.meas.clear();
        self.selected = None;
        self.last_confirmed = None;
        self.connecting_since = now;
        self.direct_ups.clear();
    }

    pub(crate) fn clear_security(&mut self, now: Duration) -> Option<(u32, Route)> {
        self.initiating = None;
        self.retry_init_at = None;
        self.client_route = None;
        self.relay_counter = 0;
        // The replay cache and hello freshness memory belong to the torn-down
        // security state: answering a replayed INIT with the dead session's
        // cached RESP/CONFIRM would authenticate nothing, and a retransmitted
        // INIT after teardown is a fresh bootstrap attempt, not a replay.
        self.newest_hello = None;
        self.replay_init = None;
        self.reset_liveness(now);
        self.session
            .take()
            .map(|state| (state.session.session_index(), state.route))
    }
}

/// Fresh injected randomness for one Noise initiation.
///
/// The engine never draws OS randomness itself. Production callers fill all
/// three values from their CSPRNG and use [`Entropy::Os`]; deterministic tests
/// may use seeded values.
#[derive(Debug, Clone, Copy)]
pub struct HybridEntropy {
    /// Noise handshake entropy consumed by the crypto crate.
    pub entropy: Entropy,
    /// Random boot identifier. The engine adopts the first value it sees for
    /// its lifetime; per-boot hello counters then increase monotonically.
    pub boot: u64,
    /// Random candidate passed to `allocate_session_index` (CX-53/CX-54).
    pub session_candidate: u32,
}

impl HybridEntropy {
    /// Deterministic injected entropy for tests.
    #[must_use]
    pub const fn seeded(seed: [u8; 32], boot: u64, session_candidate: u32) -> Self {
        Self {
            entropy: Entropy::Seeded(seed),
            boot,
            session_candidate,
        }
    }

    /// Production OS entropy through a caller-owned CSPRNG fill function.
    ///
    /// The function pointer is passed to the crypto crate unchanged; this
    /// engine never calls the operating system itself.
    #[must_use]
    pub const fn os(fill: fn(&mut [u8]) -> bool, boot: u64, session_candidate: u32) -> Self {
        Self {
            entropy: Entropy::Os(fill),
            boot,
            session_candidate,
        }
    }
}

pub(crate) type EntropySource = Box<dyn FnMut() -> HybridEntropy + Send>;

/// Node-wide sans-IO hybrid peer-link engine.
///
/// Phase 2a implements the authenticated Noise control-session bootstrap,
/// session-indexed encrypted control records, payload confirmation gating,
/// per-chain encrypted ping/pong measurement doubling as NAT keepalive and
/// punch probe, direct-chain liveness with relay fallback, RTT path selection
/// with margin/holddown hysteresis, freshness-driven peer states over
/// direct routes and the single configured relay route, binary addr-exchange
/// over the authenticated session, runtime-learned direct candidates and
/// authenticated INIT arrival-route evidence, authenticated hole punching
/// (the ping is the punch) and deterministic chain failover during initiation.
pub struct HybridEngine {
    pub(crate) local: NodeId,
    pub(crate) key: Arc<NodeKey>,
    /// Present only with a configured relay: the worker registration (CX-62).
    pub(crate) registration: Option<RelayRegistration<NodeId, BoxedRelaySigner>>,
    pub(crate) local_addrs: Vec<SocketAddr>,
    pub(crate) noise: NoiseControl,
    pub(crate) entropy: EntropySource,
    pub(crate) pins: BTreeSet<NodeId>,
    pub(crate) invite: Option<OpenInvite>,
    /// Start and count of the window of [`MAX_UNKNOWN_READS_PER_WINDOW`].
    pub(crate) unknown_reads: (Duration, usize),
    pub(crate) peers: BTreeMap<NodeId, PeerEntry>,
    /// Routing evidence keyed by the `(session index, bootstrap route)` pair.
    /// Indexes are unique only per peer (CX-53), so two pinned peers may
    /// collide on one key — most realistically two nodes sharing one external
    /// endpoint. The value is the set of every peer whose live session
    /// bootstrapped on that key; storing one peer per key would overwrite or
    /// erase the other peers' evidence on collision or teardown. Bounded
    /// because each peer owns exactly one session, hence appears in exactly
    /// one key's set, and the set deduplicates.
    pub(crate) session_indices: BTreeMap<(u32, Route), BTreeSet<NodeId>>,
    pub(crate) unknown_index_counts: BTreeMap<Route, (u64, Duration)>,
    pub(crate) init_rates: BTreeMap<Route, InitRate>,
    pub(crate) outputs: VecDeque<HybridOutput>,
    pub(crate) next_hello_counter: u32,
    pub(crate) boot: u64,
    pub(crate) now: Duration,
}

impl fmt::Debug for HybridEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HybridEngine")
            .field("local", &self.local)
            .field("registration", &self.registration)
            .field("noise", &self.noise)
            .field("pins", &self.pins)
            .field("peers", &self.peers)
            .field("session_indices", &self.session_indices)
            .field("outputs", &self.outputs)
            .finish_non_exhaustive()
    }
}
