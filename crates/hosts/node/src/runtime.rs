use crate::block_on::{block_on, block_on_deadline};
use crate::conn::NodeConn;
use crate::error::{LivePinError, NodeError, NodeOpError};
use crate::incoming::Incoming;
use crate::live_pin::{LivePinReceiver, LivePinSubmitter, drain_live_pins, live_pin_channel};
use crate::pairing::{ConnectedNotice, Message, PairingService};
use crate::status::{PeerStatus, StatusMap};
use lattice_hybrid_engine::{HybridConfig, HybridEngine, HybridEntropy, HybridInput};
use lattice_link_contract::{Chain, DatagramIo, LinkInput, NodeId, PeerLink};
use lattice_link_hybrid::LinkHybrid;
use lattice_link_udp::{UdpIo, UdpWake};
use lattice_pairing::{Config, Role, load_config, load_or_create_identity};
use lattice_reliable_contract::ReliableTransport;
use lattice_reliable_quic::{
    PairingEvent, QuicIdentity, ReliableQuic, ReliableQuicHandle, SignFn, WakeFn,
};
use lattice_rpc::RpcPeer;
use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tokio::sync::watch;

use crate::config::{NodeOptions, Relay};

mod pairing_start;

/// Minimum sleep even for an already-expired timer, preventing a busy loop.
pub(crate) const MIN_OWNER_WAIT: Duration = Duration::from_millis(1);
/// Pause after a failed readiness poll, so a broken poller cannot spin the
/// owner. Never taken on the normal idle path (LD-13).
pub(crate) const POLL_FAILURE_BACKOFF: Duration = Duration::from_millis(10);

type NodeLink = LinkHybrid<UdpIo>;
type Transport = ReliableQuic<NodeLink>;

/// Namespace for node runtime construction.
#[derive(Debug, Clone, Copy, Default)]
pub struct NodeRuntime;

/// Running node facade owned by the caller.
///
/// The handle is synchronous and small: connect/RPC helpers, the inbound
/// connection stream, read-only peer snapshots, identity, live-pin submission,
/// and shutdown. It exposes no mutable transport interior.
pub struct NodeHandle {
    local_id: NodeId,
    rpc: RpcPeer<ReliableQuicHandle>,
    pins: watch::Receiver<BTreeSet<NodeId>>,
    live_pins: LivePinSubmitter,
    status: watch::Receiver<StatusMap>,
    link_errors: watch::Receiver<u64>,
    wakeups: watch::Receiver<u64>,
    stop: watch::Sender<bool>,
    wake: UdpWake,
    owner: Option<JoinHandle<()>>,
    incoming_taken: bool,
    /// Testkit serving threads; each ends once the transport closes.
    workers: Vec<JoinHandle<()>>,
    notice: ConnectedNotice,
    /// Taken by the pairing service, which only product nodes start.
    pairing_inbox: Option<Receiver<Message>>,
    pairing: Option<PairingService>,
}

/// Clonable async dialer of one running node.
///
/// It holds only a command handle to the transport owner, so it is cheap to
/// move into a task; dials fail `Closed` once the node shuts down (RL-25).
#[derive(Clone)]
pub struct NodeDialer {
    transport: ReliableQuicHandle,
    notice: ConnectedNotice,
}

impl NodeDialer {
    /// Connects to `peer`, or reuses its connection (RL-1).
    ///
    /// While the transport re-dials `peer`, the call waits for that re-dial
    /// and fails only with `Auth` or `Closed` (RL-26, RL-27).
    pub async fn connect(&self, peer: NodeId) -> Result<NodeConn, lattice_rpc::RpcError> {
        let conn = RpcPeer::new(self.transport.clone()).connect(peer).await?;
        self.notice.connected(peer);
        Ok(NodeConn::new(conn))
    }
}

impl NodeRuntime {
    /// Loads pairing state, installs the complete startup snapshot, and starts
    /// the transport owner thread.
    ///
    /// The configuration must already exist and be valid. It is never
    /// reloaded. Startup ordering is strict: all pins and all configured chains
    /// are installed in the sans-IO engine before the engine is attached to
    /// UDP or QUIC can emit or admit peer payload.
    pub fn start(options: &NodeOptions) -> Result<NodeHandle, NodeError> {
        Self::start_with_config(options, load_config(options.data_dir())?)
    }

    /// Like [`Self::start`], from a startup snapshot the caller already
    /// loaded from `options`' data directory, so one process reads
    /// `config.toml` once (LD-5). The file is not read again.
    pub fn start_with_config(
        options: &NodeOptions,
        config: Config,
    ) -> Result<NodeHandle, NodeError> {
        let key = load_or_create_identity(options.data_dir())?;
        let relay = match options.relay() {
            Relay::Explicit(relay) => Some(relay),
            Relay::Configured => config.relay().filter(|_| config.role() == Role::Worker),
            Relay::Through(_) => None,
        };
        let mut engine = match relay {
            Some(relay) => {
                HybridEngine::from_key(key.clone(), HybridConfig { relay }, entropy_source()?)
            }
            None => HybridEngine::without_relay(key.clone(), entropy_source()?),
        };
        let through = match options.relay() {
            Relay::Through(relay) => Some(Chain::relayed(relay)),
            Relay::Explicit(_) | Relay::Configured => None,
        };
        install_startup(&mut engine, &config, through)?;
        let io = UdpIo::bind(options.bind())?;
        install_local_candidate(&mut engine, options.bind(), io.local_addr());
        let epoch = Instant::now();
        let wake = io.waker();
        let transport = build_transport(engine, io, key, epoch)?;
        spawn_runtime(transport, config, epoch, wake)
    }
}

impl NodeHandle {
    /// Local connectivity identity.
    #[must_use]
    pub const fn local_id(&self) -> NodeId {
        self.local_id
    }

    /// Connects to `peer` and returns a synchronous RPC facade.
    pub fn connect(&self, peer: NodeId) -> Result<NodeConn, lattice_rpc::RpcError> {
        let conn = block_on(self.rpc.connect(peer))?;
        self.notice.connected(peer);
        Ok(NodeConn::new(conn))
    }

    /// Connects to `peer` with a caller-local deadline.
    ///
    /// Deadline expiry drops only the local connect wait. It is not wire-level
    /// cancellation and no connection is returned on expiry; the intended
    /// short-lived probe pattern is to report the deadline and shut down the
    /// probe node, letting transport teardown abandon any in-flight dial.
    pub fn connect_with_timeout(
        &self,
        peer: NodeId,
        timeout: Duration,
    ) -> Result<NodeConn, NodeOpError> {
        let conn = block_on_deadline(self.rpc.connect(peer), timeout)
            .ok_or(NodeOpError::Deadline)?
            .map_err(NodeOpError::Rpc)?;
        self.notice.connected(peer);
        Ok(NodeConn::new(conn))
    }

    /// A clonable async dialer over this node's transport.
    ///
    /// Its connect waits for an RL-15 re-dial instead of dialing (RL-27).
    #[must_use]
    pub fn dialer(&self) -> NodeDialer {
        NodeDialer {
            transport: self.rpc.transport().clone(),
            notice: self.notice.clone(),
        }
    }

    /// Installs or replaces one peer pin and its externally supplied chains in
    /// the running connectivity engine (PAIR-51).
    ///
    /// The caller remains responsible for payload validation and for persisting
    /// the pin first (PAIR-49, PAIR-50, PAIR-53). This synchronous call is
    /// wait-free: `Ok` means the bounded owner queue accepted the command, not
    /// that application has completed. While the owner keeps running, accepted
    /// commands are applied in submission order. No completion acknowledgement
    /// exists: [`Self::status_watch`] publishes connectivity changes, not
    /// command application itself, and an unchanged-chain command for a peer
    /// already `Connecting` or `Lost` can legitimately publish no new snapshot.
    /// [`Self::incoming`] uses the dynamic pin set for admission. An unchanged
    /// chain set does not tear down an existing session or handshake (CX-57),
    /// though installation can still trigger initiation for a sessionless
    /// peer; a changed set follows `add_chains` replacement semantics.
    ///
    /// # Errors
    ///
    /// [`LivePinError::InvalidPeer`] when the identity fails connectivity's
    /// CX-44 boundary validation, [`LivePinError::SelfPeer`] when `peer` is
    /// this node, [`LivePinError::Full`] when
    /// [`crate::LIVE_PIN_COMMAND_CAPACITY`] commands are already waiting, and
    /// [`LivePinError::Closed`] after owner shutdown.
    pub fn live_pin(&self, peer: NodeId, chains: Vec<Chain>) -> Result<(), LivePinError> {
        self.live_pins.submit(peer, chains, None)
    }

    /// A receiver of every status snapshot the owner publishes.
    ///
    /// `changed().await` wakes on each new snapshot without polling.
    #[must_use]
    pub fn status_watch(&self) -> watch::Receiver<StatusMap> {
        self.status.clone()
    }

    /// Takes the node's single stream of authenticated inbound connections.
    ///
    /// Until it is taken, inbound connections wait in the transport. A
    /// second call fails with [`NodeOpError::Taken`].
    pub fn incoming(&mut self) -> Result<Incoming, NodeOpError> {
        if self.incoming_taken {
            return Err(NodeOpError::Taken);
        }
        self.incoming_taken = true;
        Ok(Incoming::new(
            self.rpc.transport().clone(),
            self.pins.clone(),
            self.notice.clone(),
        ))
    }

    /// Serves the protocol test fixtures on the inbound connection stream
    /// (RT-1 explicit test-only mode). Takes [`Self::incoming`].
    #[cfg(feature = "testkit")]
    pub fn serve_testkit(&mut self) -> Result<(), NodeError> {
        let incoming = self.incoming().map_err(|_| NodeError::IncomingTaken)?;
        let server = crate::testkit::spawn_server(incoming)?;
        self.workers.push(server);
        Ok(())
    }

    /// Latest connectivity status of one pinned peer, when present locally.
    #[must_use]
    pub fn peer_status(&self, peer: NodeId) -> Option<PeerStatus> {
        self.status.borrow().get(&peer).copied()
    }

    /// Latest immutable status snapshot for all pinned peers, startup and live.
    #[must_use]
    pub fn status_snapshot(&self) -> StatusMap {
        self.status.borrow().clone()
    }

    /// Monotonic count of link error reports observed by the owner.
    ///
    /// Ordinary UDP datagram loss is silent and is not counted. The underlying
    /// link reports persistent receive-side I/O failure and other out-of-band
    /// processing failures; a nonzero value is historical evidence, while
    /// continued growth means new failures are still being observed.
    #[must_use]
    pub fn link_error_count(&self) -> u64 {
        *self.link_errors.borrow()
    }

    /// Monotonic count of owner-loop wakeups.
    ///
    /// The owner wakes only for a datagram, a command, or a due timer
    /// (LD-13), so an idle node with nothing due keeps this count flat.
    #[must_use]
    pub fn owner_wakeups(&self) -> u64 {
        *self.wakeups.borrow()
    }

    /// Gracefully closes QUIC, stops the owner loop, and joins its thread.
    ///
    /// Calling it more than once is harmless. Individual stream failures do
    /// not affect this owner lifecycle operation.
    pub fn shutdown(&mut self) -> Result<(), NodeError> {
        // Before the transport, which its removals go to.
        let mut clean = self.pairing.take().is_none_or(|mut pairing| pairing.stop());
        if let Some(owner) = self.owner.take() {
            // RL-25: pending accepts fail with `Closed`, ending every stream.
            block_on(self.rpc.shutdown());
            clean &= self.stop.send(true).is_ok();
            self.wake.wake();
            clean &= owner.join().is_ok();
        }
        for worker in self.workers.drain(..) {
            clean &= worker.join().is_ok();
        }
        if clean {
            Ok(())
        } else {
            Err(NodeError::OwnerJoin)
        }
    }
}

impl Drop for NodeHandle {
    fn drop(&mut self) {
        match self.shutdown() {
            Ok(()) | Err(_) => {}
        }
    }
}

fn entropy_source() -> Result<impl FnMut() -> HybridEntropy, NodeError> {
    let mut fresh = [0_u8; 12];
    getrandom::fill(&mut fresh).map_err(|error| NodeError::Entropy(error.to_string()))?;
    let boot = u64::from_be_bytes(first_eight(&fresh));
    let session_base = u32::from_be_bytes(last_four(&fresh));
    let mut counter = 0_u32;
    Ok(move || {
        counter = counter.wrapping_add(1);
        let mut candidate = [0_u8; 4];
        let fresh = getrandom::fill(&mut candidate).ok().map(|()| candidate);
        HybridEntropy::os(
            os_fill,
            boot,
            session_candidate(session_base, counter, fresh),
        )
    })
}

fn first_eight(bytes: &[u8; 12]) -> [u8; 8] {
    let mut out = [0_u8; 8];
    out.copy_from_slice(&bytes[..8]);
    out
}

fn last_four(bytes: &[u8; 12]) -> [u8; 4] {
    let mut out = [0_u8; 4];
    out.copy_from_slice(&bytes[8..]);
    out
}

fn session_candidate(session_base: u32, counter: u32, fresh: Option<[u8; 4]>) -> u32 {
    fresh.map_or_else(
        // Noise entropy uses the same fallible OS source and fails the
        // initiation when the failure is persistent. This fallback only avoids
        // fabricating an error channel the entropy draw type cannot carry.
        || session_base.wrapping_add(counter),
        u32::from_be_bytes,
    )
}

fn os_fill(out: &mut [u8]) -> bool {
    getrandom::fill(out).is_ok()
}

fn install_startup(
    engine: &mut HybridEngine,
    config: &Config,
    through: Option<Chain>,
) -> Result<(), NodeError> {
    let pins = config.startup_pins();
    for pin in &pins {
        engine.pin(Duration::ZERO, pin.peer_id)?;
    }
    for pin in &pins {
        let chains: Vec<Chain> = pin.chains.iter().copied().chain(through).collect();
        engine.add_chains(Duration::ZERO, pin.peer_id, &chains)?;
    }
    Ok(())
}

fn install_local_candidate(engine: &mut HybridEngine, bind: SocketAddr, actual: SocketAddr) {
    if let Some(candidate) = direct_candidate(bind, actual) {
        engine.handle(HybridInput::LocalAddrs(vec![candidate]));
    }
}

fn direct_candidate(bind: SocketAddr, actual: SocketAddr) -> Option<SocketAddr> {
    (!bind.ip().is_unspecified()).then_some(actual)
}

fn build_transport(
    engine: HybridEngine,
    io: UdpIo,
    key: lattice_identity::NodeKey,
    epoch: Instant,
) -> Result<Transport, NodeError> {
    let local = key.node_id();
    let signer_key = key.clone();
    let sign: SignFn = Arc::new(move |message| signer_key.sign(message));
    let identity = QuicIdentity::new(local, sign);
    let wake = io.waker();
    let ring: WakeFn = Arc::new(move || wake.wake());
    let link = LinkHybrid::new(io, engine);
    Ok(ReliableQuic::with_identity_and_wake(
        link, identity, epoch, ring,
    )?)
}

fn spawn_runtime(
    mut transport: Transport,
    config: Config,
    epoch: Instant,
    wake: UdpWake,
) -> Result<NodeHandle, NodeError> {
    let peers = pinned_peers(&config);
    let initial = snapshot_of(&transport, &peers);
    let (status_tx, status_rx) = watch::channel(initial);
    let (pinset_tx, pinset_rx) = watch::channel(peers.clone());
    let rpc_handle = transport.handle();
    let local_id = rpc_handle.local_id();
    let (live_pins, live_pin_rx) = live_pin_channel(wake.clone(), local_id);
    let (link_error_tx, link_error_rx) = watch::channel(transport.link_error_count());
    let (wakeup_tx, wakeup_rx) = watch::channel(0);
    let (stop_tx, stop_rx) = watch::channel(false);
    let (notice, pairing_inbox) = ConnectedNotice::channel();
    let publish = Publish {
        notice: notice.clone(),
        status: status_tx,
        pins: pinset_tx,
        link_errors: link_error_tx,
        wakeups: wakeup_tx,
    };
    let owner = thread::Builder::new()
        .name("lattice-node-owner".to_owned())
        .spawn(move || {
            owner_loop(
                &mut transport,
                peers,
                &live_pin_rx,
                epoch,
                &publish,
                &stop_rx,
            );
        })
        .map_err(NodeError::Spawn)?;
    Ok(NodeHandle {
        local_id,
        rpc: RpcPeer::new(rpc_handle),
        pins: pinset_rx,
        live_pins,
        status: status_rx,
        link_errors: link_error_rx,
        wakeups: wakeup_rx,
        stop: stop_tx,
        wake,
        owner: Some(owner),
        incoming_taken: false,
        workers: Vec::new(),
        notice,
        pairing_inbox: Some(pairing_inbox),
        pairing: None,
    })
}

fn pinned_peers(config: &Config) -> BTreeSet<NodeId> {
    config
        .startup_pins()
        .into_iter()
        .map(|pin| pin.peer_id)
        .collect()
}

fn snapshot_of(transport: &Transport, peers: &BTreeSet<NodeId>) -> StatusMap {
    peers
        .iter()
        .map(|peer| {
            let status = PeerStatus {
                state: transport.link().state(*peer),
                path: transport.link().path(*peer),
                rtt: transport.link().rtt(*peer),
            };
            (*peer, status)
        })
        .collect()
}

/// The owner's read-only publications to the handle.
struct Publish {
    notice: ConnectedNotice,
    status: watch::Sender<StatusMap>,
    pins: watch::Sender<BTreeSet<NodeId>>,
    link_errors: watch::Sender<u64>,
    wakeups: watch::Sender<u64>,
}

/// Drives the transport in turns: pump, publish, then block until a
/// datagram, a command or network change, a stop, or the next deadline
/// (LD-13). The socket caps one turn's datagrams (LD-25).
fn owner_loop(
    transport: &mut Transport,
    mut peers: BTreeSet<NodeId>,
    live_pins: &LivePinReceiver,
    epoch: Instant,
    publish: &Publish,
    stop: &watch::Receiver<bool>,
) {
    let mut published = snapshot_of(transport, &peers);
    let mut published_link_errors = transport.link_error_count();
    let mut wakeups = 0_u64;
    while !*stop.borrow() {
        let now = epoch.elapsed();
        transport.handle_link_input(now, LinkInput::IoReady);
        if !drain_live_pins(
            transport.link_mut(),
            &mut peers,
            live_pins,
            now,
            &publish.pins,
        ) {
            break;
        }
        transport.drive(now);
        if !drain_pairing(transport, &mut peers, publish) {
            break;
        }
        if !publish_status(transport, &peers, publish, &mut published) {
            break;
        }
        if !publish_link_errors(transport, publish, &mut published_link_errors) {
            break;
        }
        let wait = owner_wait_duration(epoch.elapsed(), transport.deadline());
        wait_for_io(transport, wait);
        wakeups = wakeups.saturating_add(1);
        if publish.wakeups.send(wakeups).is_err() {
            break;
        }
    }
}

/// Hands what the link learned about pairing to the pairing thread. An
/// accepted peer joins the pin set first, so its connection is admitted.
/// `false` stops the owner, like a lost publication.
fn drain_pairing(
    transport: &mut Transport,
    peers: &mut BTreeSet<NodeId>,
    publish: &Publish,
) -> bool {
    while let Some(event) = transport.poll_pairing() {
        match event {
            PairingEvent::Accepted { peer, name } => {
                if peers.insert(peer) && publish.pins.send(peers.clone()).is_err() {
                    return false;
                }
                publish.notice.accepted(peer, name);
            }
            PairingEvent::Connected { peer } => publish.notice.reconnected(peer),
        }
    }
    true
}

/// Publishes a changed peer-status snapshot. `false` means every receiver
/// went away and the owner stops.
fn publish_status(
    transport: &Transport,
    peers: &BTreeSet<NodeId>,
    publish: &Publish,
    published: &mut StatusMap,
) -> bool {
    let current = snapshot_of(transport, peers);
    if current == *published {
        return true;
    }
    if publish.status.send(current.clone()).is_err() {
        return false;
    }
    *published = current;
    true
}

/// Publishes a changed monotonic link-error count.
fn publish_link_errors(transport: &Transport, publish: &Publish, published: &mut u64) -> bool {
    let current = transport.link_error_count();
    if current == *published {
        return true;
    }
    if publish.link_errors.send(current).is_err() {
        return false;
    }
    *published = current;
    true
}

/// Blocks for readiness or the next deadline, backing off if readiness
/// polling itself fails so a broken poller cannot spin the owner.
fn wait_for_io(transport: &mut Transport, wait: Option<Duration>) {
    if transport.link_mut().io_mut().wait(wait).is_err() {
        thread::sleep(wait.map_or(POLL_FAILURE_BACKOFF, |wait| wait.min(POLL_FAILURE_BACKOFF)));
    }
}

/// How long the owner may block: until the next deadline, floored so an
/// expired one cannot busy-loop, or with no timeout when nothing is due.
fn owner_wait_duration(now: Duration, deadline: Option<Duration>) -> Option<Duration> {
    deadline.map(|deadline| deadline.saturating_sub(now).max(MIN_OWNER_WAIT))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_hybrid_engine::{HybridOutput, PAYLOAD_BIT};
    use lattice_link_contract::Chain;
    use lattice_pairing::{Config, PeerPin, Role};
    use std::net::{IpAddr, Ipv4Addr};

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
    }

    #[test]
    fn local_candidate_only_for_nonzero_ip_bind() {
        assert_eq!(
            direct_candidate(addr(0), addr(45_000)),
            Some(addr(45_000)),
            "case=nonzero_ip"
        );
        assert_eq!(
            direct_candidate(
                SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 9_001),
                addr(45_001),
            ),
            None,
            "case=wildcard"
        );
    }

    #[test]
    fn startup_installs_every_pin_before_chains() {
        let a = lattice_identity::NodeKey::from_seed([2; 32]).node_id();
        let b = lattice_identity::NodeKey::from_seed([3; 32]).node_id();
        let chain = Chain::direct(addr(40_000));
        let mut config = Config::new(Role::Deck, Vec::new(), None).expect("config");
        config
            .upsert_peer(
                PeerPin::new(
                    a,
                    None,
                    vec![lattice_link_contract::PeerAddr::new(a, chain)],
                )
                .expect("pin a"),
            )
            .expect("upsert a");
        config
            .upsert_peer(
                PeerPin::new(
                    b,
                    None,
                    vec![lattice_link_contract::PeerAddr::new(b, chain)],
                )
                .expect("pin b"),
            )
            .expect("upsert b");
        let mut engine = HybridEngine::from_key(
            lattice_identity::NodeKey::from_seed([1; 32]),
            HybridConfig { relay: addr(9_000) },
            entropy_source().expect("test entropy"),
        );
        install_startup(&mut engine, &config, None).expect("startup pins");
        assert_eq!(
            engine.state(a),
            Some(lattice_link_contract::PeerState::Connecting)
        );
        assert_eq!(
            engine.state(b),
            Some(lattice_link_contract::PeerState::Connecting)
        );
        let mut transmits = 0_usize;
        while let Some(output) = engine.poll_output() {
            if let HybridOutput::Transmit(transmit) = output {
                transmits = transmits.saturating_add(1);
                assert!(
                    transmit
                        .bytes()
                        .first()
                        .is_some_and(|first| first & PAYLOAD_BIT == 0),
                    "case=no_peer_payload_before_quic_construction"
                );
            }
        }
        assert!(transmits > 0, "case=control_initiation_queued");
    }

    #[test]
    fn owner_wait_follows_the_deadline_and_never_ticks() {
        assert_eq!(
            owner_wait_duration(Duration::ZERO, None),
            None,
            "case=nothing_due_blocks_without_timeout"
        );
        assert_eq!(
            owner_wait_duration(Duration::ZERO, Some(Duration::from_secs(30))),
            Some(Duration::from_secs(30)),
            "case=far_deadline_uncapped"
        );
        assert_eq!(
            owner_wait_duration(Duration::ZERO, Some(Duration::from_millis(4))),
            Some(Duration::from_millis(4)),
            "case=future_deadline"
        );
        assert_eq!(
            owner_wait_duration(Duration::from_millis(9), Some(Duration::from_millis(3))),
            Some(MIN_OWNER_WAIT),
            "case=expired_deadline_floor"
        );
    }

    #[test]
    fn entropy_session_candidates_use_fresh_bytes_per_draw() {
        assert_eq!(
            session_candidate(9, 1, Some([1, 2, 3, 4])),
            u32::from_be_bytes([1, 2, 3, 4]),
            "case=fresh_bytes_used"
        );
        assert_ne!(
            session_candidate(9, 1, Some([0, 0, 0, 1])),
            session_candidate(9, 1, Some([0, 0, 0, 2])),
            "case=candidate_changes_with_draw"
        );
        assert_eq!(
            session_candidate(9, 3, None),
            12,
            "case=os_failure_fallback"
        );
    }
}
