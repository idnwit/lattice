use super::state::*;
use super::wire::*;
use crate::addrs::MAX_ADDR_CHAINS;
use crate::{HybridConfig, HybridInput, HybridOutput};
use bytes::Bytes;
use lattice_identity::NodeKey;
use lattice_link_contract::{
    Chain, LinkError, MAX_DATAGRAM, NodeId, PathKind, PeerState, dedupe_chains,
};
use lattice_link_crypto::{NoiseControl, sign_relay_proof};
use lattice_relay_proto::{BoxedRelaySigner, RelayClientEngine, RelayFrame};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

impl HybridEngine {
    /// Creates an engine whose relay proofs and Noise sessions use `key`.
    ///
    /// `entropy` is invoked once for every Noise handshake and must return
    /// fresh cryptographic entropy in production (`Entropy::Os` with the
    /// caller's fill function). Tests normally return deterministic
    /// `Entropy::Seeded` values. The engine itself never touches OS entropy.
    #[must_use]
    pub fn from_key<E>(key: NodeKey, config: HybridConfig, entropy: E) -> Self
    where
        E: FnMut() -> HybridEntropy + Send + 'static,
    {
        let mut engine = Self::build(key, config.relay, true, entropy);
        // CX-62: a configured relay is node connectivity infrastructure, not a
        // peer-initiated side effect. Queue registration eagerly even before
        // pins, chains, or outbound session attempts exist.
        engine.start(Duration::ZERO);
        engine
    }

    /// Creates an engine with no relay endpoint (PAIR-39): it never
    /// registers, discovers, or forwards through a relay, so peers connect
    /// over direct chains only. `entropy` is as for [`Self::from_key`].
    #[must_use]
    pub fn without_relay<E>(key: NodeKey, entropy: E) -> Self
    where
        E: FnMut() -> HybridEntropy + Send + 'static,
    {
        // The unspecified address is never a datagram source, so relay
        // routing never matches it; `relay_enabled` keeps the client idle.
        Self::build(key, SocketAddr::from(([0, 0, 0, 0], 0)), false, entropy)
    }

    fn build<E>(key: NodeKey, relay: SocketAddr, relay_enabled: bool, entropy: E) -> Self
    where
        E: FnMut() -> HybridEntropy + Send + 'static,
    {
        let key = Arc::new(key);
        let local = key.node_id();
        let signer_key = Arc::clone(&key);
        Self {
            local,
            key,
            relay_client: RelayClientEngine::new(
                local,
                relay,
                BoxedRelaySigner::new(move |nonce| sign_relay_proof(&signer_key, nonce)),
            ),
            relay_enabled,
            relay_started: false,
            relay_retry_at: None,
            local_addrs: Vec::new(),
            noise: NoiseControl,
            entropy: Box::new(entropy),
            pins: BTreeSet::new(),
            peers: BTreeMap::new(),
            session_indices: BTreeMap::new(),
            unknown_index_counts: BTreeMap::new(),
            init_rates: BTreeMap::new(),
            outputs: VecDeque::new(),
            next_hello_counter: 0,
            boot: 0,
            now: Duration::ZERO,
        }
    }

    /// Local node identity.
    #[must_use]
    pub const fn local_id(&self) -> NodeId {
        self.local
    }

    /// Installs the peer trust pin used by control-session admission.
    ///
    /// # Errors
    ///
    /// [`LinkError::InvalidPeer`] when `peer` fails the CX-44 validity checks.
    pub fn pin(&mut self, now: Duration, peer: NodeId) -> Result<(), LinkError> {
        self.now = now;
        validate_identity(peer)?;
        self.pins.insert(peer);
        let created = !self.peers.contains_key(&peer);
        self.peers
            .entry(peer)
            .or_insert_with(|| PeerEntry::lost(now));
        self.refresh(peer);
        self.ensure_initiation(peer, now);
        if created {
            self.publish_initial(peer);
        }
        Ok(())
    }

    /// Records `peer` as routing evidence for one session bootstrap key.
    /// Collision-safe: the per-key set accumulates every peer that owns the
    /// key instead of overwriting the previous one. Takes the map rather
    /// than `self` so callers holding a peer-entry borrow can use it.
    pub(crate) fn insert_session_index(
        indices: &mut BTreeMap<(u32, Route), BTreeSet<NodeId>>,
        key: (u32, Route),
        peer: NodeId,
    ) {
        indices.entry(key).or_default().insert(peer);
    }

    /// Drops exactly `peer`'s routing evidence for one session bootstrap
    /// key. Other peers colliding on the same key keep their evidence; the
    /// key itself disappears only when its last owner leaves.
    pub(crate) fn remove_session_index(
        indices: &mut BTreeMap<(u32, Route), BTreeSet<NodeId>>,
        key: (u32, Route),
        peer: NodeId,
    ) {
        if let Some(set) = indices.get_mut(&key) {
            set.remove(&peer);
            if set.is_empty() {
                indices.remove(&key);
            }
        }
    }

    /// Removes the peer trust pin. Runtime chain state is kept, but the
    /// control session is not admissible without the pin and is dropped.
    pub fn unpin(&mut self, now: Duration, peer: NodeId) {
        self.now = now;
        self.pins.remove(&peer);
        if let Some(entry) = self.peers.get_mut(&peer)
            && let Some(index) = entry.clear_security(now)
        {
            Self::remove_session_index(&mut self.session_indices, index, peer);
        }
        self.outputs.retain(
            |output| !matches!(output, HybridOutput::Datagram { peer: p, .. } if *p == peer),
        );
        self.refresh(peer);
    }

    /// Whether `peer` currently holds an installed trust pin.
    #[must_use]
    pub fn is_pinned(&self, peer: NodeId) -> bool {
        self.pins.contains(&peer)
    }

    /// Installs or replaces the peer's externally supplied chain set.
    ///
    /// # Errors
    ///
    /// [`LinkError::InvalidPeer`] when `peer` fails the CX-44 validity checks.
    pub fn add_chains(
        &mut self,
        now: Duration,
        peer: NodeId,
        chains: &[Chain],
    ) -> Result<(), LinkError> {
        self.now = now;
        validate_identity(peer)?;
        let deduped = dedupe_chains(chains.iter().copied());
        let created = !self.peers.contains_key(&peer);
        let entry = self
            .peers
            .entry(peer)
            .or_insert_with(|| PeerEntry::lost(now));
        // A byte-identical chain set changes nothing (CX-57): the unchanged
        // session, measurement and handshake state must not be torn down and
        // re-bootstrapped for a no-op reinstall.
        let unchanged = entry.chains == deduped;
        entry.chains = deduped;
        if !unchanged && let Some(index) = entry.clear_security(now) {
            Self::remove_session_index(&mut self.session_indices, index, peer);
        }
        self.refresh(peer);
        self.ensure_initiation(peer, now);
        if created {
            self.publish_initial(peer);
        }
        Ok(())
    }

    /// Drops the peer's chains and runtime state without removing its pin.
    pub fn remove_peer(&mut self, now: Duration, peer: NodeId) {
        self.now = now;
        if let Some(entry) = self.peers.remove(&peer)
            && let Some(session) = entry.session
        {
            Self::remove_session_index(
                &mut self.session_indices,
                (session.session.session_index(), session.route),
                peer,
            );
        }
    }

    /// Sends one upper-layer datagram to a peer, fire-and-forget.
    ///
    /// Payload is silently dropped unless it is at most [`MAX_DATAGRAM`], has
    /// [`PAYLOAD_BIT`] set in its first byte (CX-52), a Noise session is
    /// established, and selection has chosen a chain. Before selection — in
    /// particular before the first up chain — payload is ordinary UDP loss
    /// (CX-26). A send attempt still starts initiation when the pinned peer
    /// has a chain (CX-41).
    pub fn send_payload(&mut self, now: Duration, peer: NodeId, bytes: &[u8]) {
        self.now = now;
        self.ensure_initiation(peer, now);
        self.refresh(peer);
        if bytes.len() > MAX_DATAGRAM
            || bytes.first().is_none_or(|first| first & PAYLOAD_BIT == 0)
            || !self.pins.contains(&peer)
        {
            return;
        }
        let Some(entry) = self.peers.get(&peer) else {
            return;
        };
        if entry.session.is_none() {
            return;
        }
        let Some(chain) = entry.selected else {
            return;
        };
        self.send_on_chain(peer, chain, Bytes::copy_from_slice(bytes), now);
    }

    /// Whether the peer's selected chain traverses a relay.
    ///
    /// Reflects the RTT-selected chain exactly; before selection — no up or
    /// usable chain yet — there is no path to report.
    #[must_use]
    pub fn path(&self, peer: NodeId) -> Option<PathKind> {
        let chain = self.peers.get(&peer)?.selected?;
        Some(if chain.is_relayed() {
            PathKind::Relayed
        } else {
            PathKind::Direct
        })
    }

    /// Smoothed RTT of the peer's selected chain (CX-21, CX-68).
    ///
    /// Absent while no chain is selected or the selected chain has no
    /// pong sample yet.
    #[must_use]
    pub fn rtt(&self, peer: NodeId) -> Option<Duration> {
        let entry = self.peers.get(&peer)?;
        entry.meas.get(&entry.selected?)?.smoothed()
    }

    /// The peer's last published connection state.
    #[must_use]
    pub fn state(&self, peer: NodeId) -> Option<PeerState> {
        Some(self.peers.get(&peer)?.state)
    }

    /// Handles one sans-IO input.
    pub fn handle(&mut self, input: HybridInput) {
        match input {
            HybridInput::Datagram { from, bytes } => {
                if from == self.relay_client.relay() {
                    if let Ok(frame) = RelayFrame::<NodeId>::decode(&bytes) {
                        let now = self.now;
                        let outputs = self.relay_client.handle_frame(from, frame, now);
                        self.push_relay_outputs(outputs);
                    }
                } else {
                    self.handle_connectivity(Route::Direct(from), bytes, None);
                }
            }
            HybridInput::Timer { now } => {
                self.now = now;
                self.drive_relay_retry(now);
                let outputs = self.relay_client.tick(now);
                self.push_relay_outputs(outputs);
                self.drive_handshake_timers(now);
                self.drive_peer_timers(now);
            }
            HybridInput::LocalAddrs(addrs) => self.handle_local_addrs(addrs),
            HybridInput::NetworkChanged { now } => self.handle_network_changed(now),
            _ => {}
        }
    }

    /// Consumes the contract local-address input: the engine never enumerates
    /// OS interfaces itself. Own direct candidates refresh and the next
    /// addr-exchange cadence re-sends the changed set.
    pub(crate) fn handle_local_addrs(&mut self, addrs: Vec<SocketAddr>) {
        let mut deduped: Vec<SocketAddr> = Vec::new();
        for addr in addrs {
            if !deduped.contains(&addr) {
                deduped.push(addr);
            }
        }
        deduped.truncate(MAX_ADDR_CHAINS);
        self.local_addrs = deduped;
        self.dirty_addr_exchange();
    }

    /// Consumes a network-change observation: the relay reconnects,
    /// addr-exchange is re-dirtied, and unconfirmed peers whose bounded
    /// initiation budget is exhausted start one fresh connecting stint
    /// because the trusted signal says reachability may have returned.
    pub(crate) fn handle_network_changed(&mut self, now: Duration) {
        self.now = now;
        self.dirty_addr_exchange();
        self.relay_reconnect(now);
        let retrying: Vec<NodeId> = self
            .peers
            .iter()
            .filter_map(|(peer, entry)| {
                // Peers without a session retry directly; peers whose installed
                // session no longer blocks admission re-bootstrap too (CX-57,
                // CX-69): the network-change signal says reachability may have
                // returned, and a rebooted peer cannot answer the stale
                // session's pings.
                (self.pins.contains(peer)
                    && !entry.session_blocks_initiation(now)
                    && entry.initiating.is_none()
                    && !entry.effective_chains().is_empty())
                .then_some(*peer)
            })
            .collect();
        for peer in retrying {
            if let Some(entry) = self.peers.get_mut(&peer) {
                // The trusted network-change signal restarts the connecting
                // clock only for peers in a connecting or lost presentation;
                // a still-confirmed stale peer keeps its CX-61 evidence.
                if entry.last_confirmed.is_none() || entry.state == PeerState::Lost {
                    entry.connecting_since = now;
                }
                // The trusted network-change signal starts a fresh connecting
                // stint, so the bounded RESP-failure restart budget resets.
                entry.resp_failures = 0;
            }
            self.ensure_initiation(peer, now);
            self.refresh(peer);
        }
    }

    /// Takes the next engine output.
    pub fn poll_output(&mut self) -> Option<HybridOutput> {
        self.outputs.pop_front()
    }

    /// Next monotonic deadline the owner must observe: relay registration and
    /// keepalive, handshake retry and expiry, per-chain ping cadence and pong
    /// expiry, direct-chain down transitions, freshness/stall/lost transitions
    /// and the switch holddown. All times are caller-supplied monotonic
    /// `Duration`s; there is no wall clock. Only deadlines that would still
    /// cause a state change are reported, so a fired deadline never busy-loops.
    #[must_use]
    pub fn deadline(&self) -> Option<Duration> {
        let mut next = self.relay_client.deadline();
        let mut consider = |at: Option<Duration>| {
            if let Some(at) = at {
                next = Some(next.map_or(at, |cur: Duration| cur.min(at)));
            }
        };
        consider(self.relay_retry_at);
        for (peer, entry) in &self.peers {
            for at in self.peer_deadlines(*peer, entry) {
                consider(Some(at));
            }
        }
        next
    }
}
