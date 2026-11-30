//! The public handles of a node: `Transport`, `Conn` and the stream halves over the
//! sans-IO `Node` and its owner loop (D56; 12-node.md › Handles, rules 16–21), and the
//! dial rule (`at`, `race`).
//!
//! A handle sends a [`Call`] on the bounded command channel and gets its reply on a
//! oneshot (rule 16). Close and drop never go through the command channel: a connection's
//! close is a `watch` latch, every drop a oneshot (rules 18, 20), so a full channel never
//! loses them. Reads come pushed on each receive half's own channel (rule 17).

use crate::config::{Mode, QuicConfig};
use crate::msg::{Cmd, Value};
use crate::owner::{Call, CmdTx, RelayWatches, Reply, TransportParts};
use lattice_key::NodeId;
use lattice_relay_proto::ProbeAnswer;
use lattice_transport::{HomeRelay, RelayStatus, Transport, TransportError};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::sync::{oneshot, watch};

mod at;
mod conn;
mod race;
mod stream;
#[cfg(test)]
mod tests;

pub use at::{DIAL_BUDGET, Dialed, RelayPin};
pub use conn::QuicConn;
pub use stream::{QuicRecv, QuicSend};

/// What dropping the caller's future does to its call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IfDropped {
    /// The work runs on; its reply is dropped (rule 17).
    Run,
    /// The work stops: the dropped guard closes the channel the owner waits on.
    Stop,
}

/// Sends `cmd` and waits for its reply. A gone owner is `transport.closed`.
pub(crate) async fn call(
    cmd_tx: &CmdTx,
    cmd: Cmd,
    if_dropped: IfDropped,
) -> Result<Reply, TransportError> {
    let (tx, rx) = oneshot::channel();
    let (_guard, cancel) = match if_dropped {
        IfDropped::Run => (None, None),
        IfDropped::Stop => {
            let (guard, cancel) = oneshot::channel::<()>();
            (Some(guard), Some(cancel))
        }
    };
    let call = Call {
        cmd,
        reply: Some(tx),
        cancel,
    };
    cmd_tx
        .send(call)
        .await
        .map_err(|_| TransportError::Closed)?;
    rx.await.map_err(|_| TransportError::Closed)
}

fn into_done(r: Reply) -> Result<(), TransportError> {
    match r {
        Value::Done(r) => r,
        _ => Err(TransportError::Closed),
    }
}

fn into_conn(r: Reply) -> Result<QuicConn, TransportError> {
    match r {
        Value::Conn(r) => r.map(QuicConn::new),
        _ => Err(TransportError::Closed),
    }
}

/// A bound node: one UDP socket.
///
/// Relay mode dials every peer at its virtual address through a relay registration.
/// Direct mode dials addresses from [`QuicTransport::add_peer`].
#[derive(Debug)]
pub struct QuicTransport {
    cmd: CmdTx,
    local_id: NodeId,
    local_addr: SocketAddr,
    /// The per-node change counter (rule 19).
    network: watch::Sender<u64>,
    relays: RelayWatches,
    /// Dropped with the transport: its drop signal (rule 20).
    _dropped: oneshot::Sender<()>,
}

/// Moves a relay-mode transport to another home relay (specs/10-settings.md, rule 35).
///
/// Holds no strong reference: the transport stays owned by its host, and the node drains
/// once the transport and its connections are gone (rule 20).
#[derive(Debug, Clone)]
pub struct HomeRelayHandle {
    cmd: CmdTx,
    status: watch::Receiver<RelayStatus>,
}

impl HomeRelayHandle {
    /// Registers at `relay` from now on, on the same UDP socket. Connections through the
    /// old relay stop carrying packets. Returns `false` when the transport is gone.
    pub async fn set(&self, relay: HomeRelay) -> bool {
        let r = call(&self.cmd, Cmd::SetHome { relay }, IfDropped::Run).await;
        matches!(r, Ok(Value::Done(Ok(()))))
    }

    /// The home registration's status, updated on each change: the relay id once pinned
    /// (specs/10-settings.md, rule 39), a relay id error, the relay RTT.
    pub fn status(&self) -> Option<watch::Receiver<RelayStatus>> {
        Some(self.status.clone())
    }
}

impl QuicTransport {
    /// Binds the socket and starts the node.
    ///
    /// # Errors
    ///
    /// [`TransportError::Io`] when the socket cannot bind.
    pub async fn bind(cfg: QuicConfig) -> Result<Self, TransportError> {
        let home = match cfg.mode {
            Mode::Direct => None,
            Mode::Relay(relay) => Some(relay),
        };
        let parts = crate::owner::spawn(cfg.key, cfg.bind, home).await?;
        Ok(Self::new(parts))
    }

    pub(crate) fn new(p: TransportParts) -> Self {
        Self {
            cmd: p.cmd,
            local_id: p.local_id,
            local_addr: p.local_addr,
            network: p.network,
            relays: p.relays,
            _dropped: p.dropped,
        }
    }

    /// [`Transport::shutdown`], callable without the trait (binaries that only bind).
    ///
    /// Closes every connection with the generic close, then waits for the peers to be told,
    /// at most `SHUTDOWN_WAIT` (01-transport.md, Transport trait rules 3–4).
    pub async fn shutdown(&self) {
        // A gone owner has nothing left to close.
        call(&self.cmd, Cmd::Shutdown, IfDropped::Run)
            .await
            .map(into_done)
            .ok();
    }

    /// A handle that moves the relay registration to another home relay while this
    /// transport serves. `None` in direct-only mode, which has no relay to move.
    pub fn home_relay_handle(&self) -> Option<HomeRelayHandle> {
        let status = self.relays.home.clone()?;
        Some(HomeRelayHandle {
            cmd: self.cmd.clone(),
            status,
        })
    }

    /// Records where `peer` listens: `connect` dials it there directly.
    pub async fn add_peer(&self, peer: NodeId, addr: SocketAddr) {
        // Only a gone owner fails it; every later dial fails then too.
        call(&self.cmd, Cmd::AddPeer { peer, addr }, IfDropped::Run)
            .await
            .map(into_done)
            .ok();
    }

    /// Records `peer`'s public address: its relay at `relay` with key `relay_id`
    /// (specs/02-connectivity.md, rule 19). `connect` then dials `peer` by registering at
    /// that relay, unless it holds a registration there already; the id comes from this
    /// address, never from first contact (rule 23).
    pub async fn add_peer_relay(&self, peer: NodeId, relay: SocketAddr, relay_id: NodeId) {
        let cmd = Cmd::AddPeerRelay {
            peer,
            addr: relay,
            relay_id,
        };
        // Only a gone owner fails it; every later dial fails then too.
        call(&self.cmd, cmd, IfDropped::Run)
            .await
            .map(into_done)
            .ok();
    }

    /// Every relay registration's status, the home relay first; empty in direct mode
    /// until a dial registers at a peer's relay. Data for the relay status
    /// (specs/02-connectivity.md, Relay status; ROADMAP M2.10).
    pub fn relay_statuses(&self) -> Vec<RelayStatus> {
        self.relays.all.borrow().clone()
    }

    /// The bound UDP address (resolves a `:0` bind).
    ///
    /// # Errors
    ///
    /// Never today; kept for a socket that can go away.
    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        Ok(self.local_addr)
    }

    /// The home relay's address now; `None` in direct-only mode.
    fn home_addr(&self) -> Option<SocketAddr> {
        let home = self.relays.home.as_ref()?;
        // The `Ref` lives for this expression only (.rules/architecture.md, Ownership 4).
        Some(home.borrow().relay())
    }

    /// A new connection to `peer` through `via`, else the home relay (dial rule).
    async fn dial_relay(
        &self,
        peer: NodeId,
        via: Option<(SocketAddr, NodeId)>,
        limit: Duration,
    ) -> Result<QuicConn, TransportError> {
        into_conn(
            call(
                &self.cmd,
                Cmd::DialRelay { peer, via, limit },
                IfDropped::Stop,
            )
            .await?,
        )
    }

    /// The direct leg of the dial rule: a new QUIC connection to `peer` at `addr`, outside
    /// the reuse table. Cancelling it closes the connection (12-node.md, rule 17).
    pub(crate) async fn dial_direct(
        &self,
        peer: NodeId,
        addr: SocketAddr,
    ) -> Result<QuicConn, TransportError> {
        into_conn(call(&self.cmd, Cmd::DialAt { peer, addr }, IfDropped::Run).await?)
    }

    /// Probes whether `at` is a relay, at most `limit`.
    async fn probe(
        &self,
        at: SocketAddr,
        limit: Duration,
    ) -> Result<Option<ProbeAnswer>, TransportError> {
        match call(&self.cmd, Cmd::Probe { at, limit }, IfDropped::Stop).await? {
            Value::Probe(answer) => Ok(answer),
            _ => Err(TransportError::Closed),
        }
    }

    /// The relay id the node pinned for the contact `host` on first contact.
    async fn pin_of(&self, host: &str) -> Option<NodeId> {
        let host = host.to_owned();
        match call(&self.cmd, Cmd::PinOf { host }, IfDropped::Run).await {
            Ok(Value::Pin(pin)) => pin,
            _ => None,
        }
    }

    /// Pins `pin` for the contact `host`, or removes the pin.
    async fn set_pin(&self, host: &str, pin: Option<NodeId>) {
        let host = host.to_owned();
        // Only a gone owner fails it: nothing is left to pin then.
        call(&self.cmd, Cmd::SetPin { host, pin }, IfDropped::Run)
            .await
            .map(into_done)
            .ok();
    }
}

impl Transport for QuicTransport {
    type Conn = QuicConn;

    async fn connect(&self, peer: NodeId) -> Result<QuicConn, TransportError> {
        into_conn(call(&self.cmd, Cmd::Connect { peer }, IfDropped::Run).await?)
    }

    async fn accept(&self) -> Result<(NodeId, QuicConn), TransportError> {
        let conn = into_conn(call(&self.cmd, Cmd::Accept, IfDropped::Run).await?)?;
        Ok((conn.peer(), conn))
    }

    fn local_id(&self) -> NodeId {
        self.local_id
    }

    async fn shutdown(&self) {
        QuicTransport::shutdown(self).await;
    }

    /// Bumps the change counter; the loop sees each new value once, so changes coalesce
    /// into one `NetworkChanged` of the node (12-node.md, rule 19; 10-netcore.md, rule 13).
    fn network_changed(&self) {
        self.network.send_modify(|n| *n = n.wrapping_add(1));
    }
}
