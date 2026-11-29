//! Handles to a node's owner loop (12-node.md › Handles, rules 16–21).
//!
//! A handle sends a [`Call`] on the bounded command channel and gets its reply on a
//! oneshot (rule 16). Close and drop never go through the command channel: a connection's
//! close is a `watch` latch, every drop a oneshot (rules 18, 20), so a full channel never
//! loses them.

use crate::node::{Cmd, ConnKey};
use bytes::Bytes;
use lattice_key::NodeId;
use lattice_relay_proto::ProbeAnswer;
use lattice_transport::{CloseReason, HomeRelay, PathInfo, RelayStatus, TransportError};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};

mod stream;
#[cfg(test)]
mod tests;

pub(crate) use stream::{NodeRecv, NodeSend};

/// One request to the owner loop. `reply: None` is fire and forget.
#[derive(Debug)]
pub(crate) struct Call {
    pub(crate) cmd: Cmd,
    pub(crate) reply: Option<oneshot::Sender<Reply>>,
    /// Closes when the caller's future is dropped: the command's work stops.
    pub(crate) cancel: Option<oneshot::Receiver<()>>,
}

/// The command channel's send end.
pub(crate) type CmdTx = mpsc::Sender<Call>;

/// A reply, with handles built by the owner loop.
#[derive(Debug)]
pub(crate) enum Reply {
    Done(Result<(), TransportError>),
    Conn(Result<NodeConn, TransportError>),
    Stream(Result<(NodeSend, NodeRecv), TransportError>),
    Read(Result<Option<Bytes>, TransportError>),
    Datagram(Result<Bytes, TransportError>),
    Probe(Option<ProbeAnswer>),
    Pin(Option<NodeId>),
}

/// Sends `cmd` and waits for its reply. A gone owner is `transport.closed`.
async fn call(cmd_tx: &CmdTx, cmd: Cmd) -> Result<Reply, TransportError> {
    let (tx, rx) = oneshot::channel();
    let call = Call {
        cmd,
        reply: Some(tx),
        cancel: None,
    };
    cmd_tx
        .send(call)
        .await
        .map_err(|_| TransportError::Closed)?;
    rx.await.map_err(|_| TransportError::Closed)
}

/// [`call`] whose work stops when the returned future is dropped: the guard's drop closes
/// the cancel channel the owner loop waits on.
async fn call_cancellable(cmd_tx: &CmdTx, cmd: Cmd) -> Result<Reply, TransportError> {
    let (tx, rx) = oneshot::channel();
    let (_guard, cancel) = oneshot::channel::<()>();
    let call = Call {
        cmd,
        reply: Some(tx),
        cancel: Some(cancel),
    };
    cmd_tx
        .send(call)
        .await
        .map_err(|_| TransportError::Closed)?;
    rx.await.map_err(|_| TransportError::Closed)
}

fn into_done(r: Reply) -> Result<(), TransportError> {
    match r {
        Reply::Done(r) => r,
        _ => Err(TransportError::Closed),
    }
}

fn into_conn(r: Reply) -> Result<NodeConn, TransportError> {
    match r {
        Reply::Conn(r) => r,
        _ => Err(TransportError::Closed),
    }
}

fn into_stream(r: Reply) -> Result<(NodeSend, NodeRecv), TransportError> {
    match r {
        Reply::Stream(r) => r,
        _ => Err(TransportError::Closed),
    }
}

/// The watches the owner loop writes for a transport (rule 19).
#[derive(Debug)]
pub(crate) struct RelayWatches {
    /// Every registration's status, the home relay first.
    pub(crate) all: watch::Receiver<Vec<RelayStatus>>,
    /// The home registration's status; `None` in direct-only mode.
    pub(crate) home: Option<watch::Receiver<RelayStatus>>,
}

/// The transport handle of a `Node`.
#[derive(Debug)]
pub(crate) struct NodeTransport {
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
        let r = call(&self.cmd, Cmd::SetHome { relay }).await;
        matches!(r, Ok(Reply::Done(Ok(()))))
    }

    /// The home registration's status, updated on each change: the relay id once pinned
    /// (specs/10-settings.md, rule 39), a relay id error, the relay RTT.
    pub fn status(&self) -> Option<watch::Receiver<RelayStatus>> {
        Some(self.status.clone())
    }
}

impl NodeTransport {
    pub(crate) fn new(
        cmd: CmdTx,
        local_id: NodeId,
        local_addr: SocketAddr,
        network: watch::Sender<u64>,
        relays: RelayWatches,
        dropped: oneshot::Sender<()>,
    ) -> Self {
        Self {
            cmd,
            local_id,
            local_addr,
            network,
            relays,
            _dropped: dropped,
        }
    }

    /// The home relay handle; `None` in direct-only mode.
    pub(crate) fn home_relay_handle(&self) -> Option<HomeRelayHandle> {
        let status = self.relays.home.clone()?;
        Some(HomeRelayHandle {
            cmd: self.cmd.clone(),
            status,
        })
    }

    /// The home relay's address now; `None` in direct-only mode.
    pub(crate) fn home_addr(&self) -> Option<SocketAddr> {
        let home = self.relays.home.as_ref()?;
        // The `Ref` lives for this expression only (.rules/architecture.md, Ownership 4).
        Some(home.borrow().relay())
    }

    /// Every registration's status, the home relay first.
    pub(crate) fn relay_statuses(&self) -> Vec<RelayStatus> {
        self.relays.all.borrow().clone()
    }

    pub(crate) async fn add_peer_relay(&self, peer: NodeId, addr: SocketAddr, relay_id: NodeId) {
        let cmd = Cmd::AddPeerRelay {
            peer,
            addr,
            relay_id,
        };
        // Only a gone owner fails it; every later dial fails then too.
        call(&self.cmd, cmd).await.map(into_done).ok();
    }

    /// A new connection to `peer` through `via`, else the home relay (dial rule).
    pub(crate) async fn dial_relay(
        &self,
        peer: NodeId,
        via: Option<(SocketAddr, NodeId)>,
        limit: Duration,
    ) -> Result<NodeConn, TransportError> {
        into_conn(call_cancellable(&self.cmd, Cmd::DialRelay { peer, via, limit }).await?)
    }

    /// Probes whether `at` is a relay, at most `limit`.
    pub(crate) async fn probe(
        &self,
        at: SocketAddr,
        limit: Duration,
    ) -> Result<Option<ProbeAnswer>, TransportError> {
        match call_cancellable(&self.cmd, Cmd::Probe { at, limit }).await? {
            Reply::Probe(answer) => Ok(answer),
            _ => Err(TransportError::Closed),
        }
    }

    /// The relay id the node pinned for the contact `host` on first contact.
    pub(crate) async fn pin_of(&self, host: &str) -> Option<NodeId> {
        let host = host.to_owned();
        match call(&self.cmd, Cmd::PinOf { host }).await {
            Ok(Reply::Pin(pin)) => pin,
            _ => None,
        }
    }

    /// Pins `pin` for the contact `host`, or removes the pin.
    pub(crate) async fn set_pin(&self, host: &str, pin: Option<NodeId>) {
        let host = host.to_owned();
        // Only a gone owner fails it: nothing is left to pin then.
        call(&self.cmd, Cmd::SetPin { host, pin })
            .await
            .map(into_done)
            .ok();
    }

    pub(crate) fn local_id(&self) -> NodeId {
        self.local_id
    }

    pub(crate) fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub(crate) async fn add_peer(&self, peer: NodeId, addr: SocketAddr) {
        // Only a gone owner fails it; every later dial fails then too.
        call(&self.cmd, Cmd::AddPeer { peer, addr })
            .await
            .map(into_done)
            .ok();
    }

    pub(crate) async fn connect(&self, peer: NodeId) -> Result<NodeConn, TransportError> {
        into_conn(call(&self.cmd, Cmd::Connect { peer }).await?)
    }

    pub(crate) async fn dial_at(
        &self,
        peer: NodeId,
        addr: SocketAddr,
    ) -> Result<NodeConn, TransportError> {
        into_conn(call(&self.cmd, Cmd::DialAt { peer, addr }).await?)
    }

    pub(crate) async fn accept(&self) -> Result<(NodeId, NodeConn), TransportError> {
        let conn = into_conn(call(&self.cmd, Cmd::Accept).await?)?;
        Ok((conn.remote_id(), conn))
    }

    pub(crate) async fn shutdown(&self) {
        // A gone owner has nothing left to close.
        call(&self.cmd, Cmd::Shutdown).await.map(into_done).ok();
    }

    /// Bumps the change counter; the loop sees each new value once, so changes coalesce
    /// (rule 19).
    pub(crate) fn network_changed(&self) {
        self.network.send_modify(|n| *n = n.wrapping_add(1));
    }
}

/// What every clone of one connection handle shares.
#[derive(Debug)]
pub(crate) struct ConnShared {
    key: ConnKey,
    peer: NodeId,
    cmd: CmdTx,
    /// The connection's close latch: the first close wins (rule 18).
    close: Arc<watch::Sender<Option<CloseReason>>>,
    path: watch::Receiver<PathInfo>,
    datagram_max: usize,
    /// Sent on the last drop with the latch value then (rule 18).
    dropped: Option<oneshot::Sender<Option<CloseReason>>>,
}

impl Drop for ConnShared {
    fn drop(&mut self) {
        if let Some(tx) = self.dropped.take() {
            let close = *self.close.borrow();
            // A gone owner closed the connection already.
            tx.send(close).ok();
        }
    }
}

/// One connection handle. Clones share the close latch and the drop signal.
#[derive(Debug, Clone)]
pub(crate) struct NodeConn(Arc<ConnShared>);

/// Everything the owner loop gives a new connection handle.
pub(crate) struct ConnParts {
    pub(crate) key: ConnKey,
    pub(crate) peer: NodeId,
    pub(crate) cmd: CmdTx,
    pub(crate) close: Arc<watch::Sender<Option<CloseReason>>>,
    pub(crate) path: watch::Receiver<PathInfo>,
    pub(crate) datagram_max: usize,
    pub(crate) dropped: oneshot::Sender<Option<CloseReason>>,
}

impl NodeConn {
    pub(crate) fn new(p: ConnParts) -> Self {
        Self(Arc::new(ConnShared {
            key: p.key,
            peer: p.peer,
            cmd: p.cmd,
            close: p.close,
            path: p.path,
            datagram_max: p.datagram_max,
            dropped: Some(p.dropped),
        }))
    }

    /// Takes back a handle no caller got (rule 17): no drop signal follows.
    pub(crate) fn disarm(self) {
        if let Ok(mut shared) = Arc::try_unwrap(self.0) {
            shared.dropped = None;
        }
    }

    pub(crate) async fn open_bi(&self) -> Result<(NodeSend, NodeRecv), TransportError> {
        into_stream(call(&self.0.cmd, Cmd::OpenBi { conn: self.0.key }).await?)
    }

    pub(crate) async fn accept_bi(&self) -> Result<(NodeSend, NodeRecv), TransportError> {
        into_stream(call(&self.0.cmd, Cmd::AcceptBi { conn: self.0.key }).await?)
    }

    /// A full command channel is loss, like a lost UDP datagram (rule 19).
    pub(crate) fn send_datagram(&self, bytes: Bytes) -> Result<(), TransportError> {
        if bytes.len() > self.0.datagram_max {
            return Err(TransportError::DatagramTooLarge);
        }
        let call = Call {
            cmd: Cmd::SendDatagram {
                conn: self.0.key,
                bytes,
            },
            reply: None,
            cancel: None,
        };
        match self.0.cmd.try_send(call) {
            Ok(()) | Err(mpsc::error::TrySendError::Full(_)) => Ok(()),
            Err(mpsc::error::TrySendError::Closed(_)) => Err(TransportError::Closed),
        }
    }

    /// Not cancel-safe: no caller cancels it (rule 17).
    pub(crate) async fn recv_datagram(&self) -> Result<Bytes, TransportError> {
        match call(&self.0.cmd, Cmd::RecvDatagram { conn: self.0.key }).await? {
            Reply::Datagram(r) => r,
            _ => Err(TransportError::Closed),
        }
    }

    pub(crate) fn path(&self) -> PathInfo {
        *self.0.path.borrow()
    }

    pub(crate) fn remote_id(&self) -> NodeId {
        self.0.peer
    }

    /// Sets the close latch, only while unset: never blocks (rule 18).
    pub(crate) fn close(&self, reason: CloseReason) {
        self.0.close.send_if_modified(|now| match now {
            None => {
                *now = Some(reason);
                true
            }
            Some(_) => false,
        });
    }
}
