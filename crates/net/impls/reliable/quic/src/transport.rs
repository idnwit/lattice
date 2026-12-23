use crate::command::{Command, CommandActivity, CommandSender, ConnTicket, WakeFn};
use crate::core::QuicCore;
use crate::identity::{COMMAND_CAPACITY, QuicIdentity};
use crate::signal::NetworkChanged;
use crate::{PairingEvent, QuicConn, handle_connection};
use lattice_link_contract::{LinkInput, NodeId, PeerLink};
use lattice_reliable_contract::{CloseReason, ReliableError, ReliableTransport};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::sync::oneshot;

/// QUIC reliable transport owner and facade.
///
/// Contract operations never mutate QUIC state directly: they send bounded
/// commands to the owner core. The owner must call [`Self::drive`],
/// [`Self::handle_link_input`] and [`Self::deadline`] from its single driving loop.
#[derive(Debug)]
pub struct ReliableQuic<L: PeerLink> {
    tx: CommandSender,
    activity_rx: Receiver<()>,
    network_changed: NetworkChanged,
    core: QuicCore<L>,
}

/// Cloneable async facade handle for use while the owner object is being driven.
#[derive(Debug, Clone)]
pub struct ReliableQuicHandle {
    tx: CommandSender,
    network_changed: NetworkChanged,
    local: NodeId,
}

impl<L: PeerLink> ReliableQuic<L> {
    /// Creates the real transport over `link`, bound to `identity` and `epoch`.
    ///
    /// # Errors
    ///
    /// `Auth` when the identity does not match the link's local node id or when its
    /// signer does not match its public node id; `Io` when quinn/rustls rejects the
    /// fixed transport configuration.
    pub fn with_identity(
        link: L,
        identity: QuicIdentity,
        epoch: Instant,
    ) -> Result<Self, ReliableError> {
        Self::build(link, identity, epoch, None)
    }

    /// Like [`Self::with_identity`], and every accepted command or network
    /// change also rings `wake`, so an owner blocked on its own readiness
    /// source sees facade activity at once (LD-13).
    ///
    /// # Errors
    ///
    /// The same as [`Self::with_identity`].
    pub fn with_identity_and_wake(
        link: L,
        identity: QuicIdentity,
        epoch: Instant,
        wake: WakeFn,
    ) -> Result<Self, ReliableError> {
        Self::build(link, identity, epoch, Some(wake))
    }

    fn build(
        link: L,
        identity: QuicIdentity,
        epoch: Instant,
        wake: Option<WakeFn>,
    ) -> Result<Self, ReliableError> {
        if identity.node() != link.local_id() {
            return Err(ReliableError::Auth);
        }
        let (raw_tx, rx) = mpsc::channel(COMMAND_CAPACITY);
        let (activity, activity_rx) = CommandActivity::new(wake);
        let tx = CommandSender::new(raw_tx, activity);
        let network_changed = NetworkChanged::new();
        let core = QuicCore::new(link, identity, epoch, rx, network_changed.clone())?;
        Ok(Self {
            tx,
            activity_rx,
            network_changed,
            core,
        })
    }

    /// A cloneable command facade which can be moved to tasks while this owner is driven.
    #[must_use]
    pub fn handle(&self) -> ReliableQuicHandle {
        ReliableQuicHandle {
            tx: self.tx.clone(),
            network_changed: self.network_changed.clone(),
            local: self.core.link.local_id(),
        }
    }

    /// Peer link used by this transport.
    #[must_use]
    pub const fn link(&self) -> &L {
        &self.core.link
    }

    /// Mutable peer link for the single owner driver.
    pub const fn link_mut(&mut self) -> &mut L {
        &mut self.core.link
    }

    /// Consumes the transport and returns its peer link.
    #[must_use]
    pub fn into_link(self) -> L {
        self.core.link
    }

    /// Feeds one link owner input, then pumps QUIC once.
    pub fn handle_link_input(&mut self, now: Duration, input: LinkInput) {
        self.core.handle_link_input(now, input);
    }

    /// Drives commands, QUIC timers/events, the peer link and outbound datagrams once.
    pub fn drive(&mut self, now: Duration) {
        self.core.drive(now);
    }

    /// The next pairing event the peer link reported.
    pub fn poll_pairing(&mut self) -> Option<PairingEvent> {
        self.core.poll_pairing()
    }

    /// Count of peer-link error outputs observed by the owner core.
    ///
    /// Ordinary UDP datagram loss is silent by design. This monotonic count
    /// increments when the link implementation reports persistent receive-side
    /// I/O failure or another out-of-band processing failure; a composition
    /// root can infer ongoing failure only from continued growth.
    #[must_use]
    pub const fn link_error_count(&self) -> u64 {
        self.core.link_error_count()
    }

    /// Waits until any facade command is accepted or `timeout` elapses.
    ///
    /// This blocking owner-thread sleep primitive is coalesced: one pending
    /// notification can represent many commands, and a stale notification only
    /// causes one harmless extra pump. It never locks or mutates the QUIC core,
    /// so callers must still observe their normal timer deadline after it returns.
    pub fn wait_for_command_activity(&self, timeout: Duration) {
        match self.activity_rx.recv_timeout(timeout) {
            Ok(()) | Err(_) => {}
        }
    }

    /// Earliest monotonic deadline the owner must observe.
    pub fn deadline(&mut self) -> Option<Duration> {
        self.core.deadline()
    }
}

async fn connect_with(tx: &CommandSender, peer: NodeId) -> Result<QuicConn, ReliableError> {
    let (reply, rx) = oneshot::channel();
    tx.send(Command::Connect { peer, reply })
        .await
        .map_err(|_| ReliableError::Closed)?;
    let ticket = rx.await.map_err(|_| ReliableError::Closed)??;
    Ok(handle_connection(tx.clone(), ticket))
}

async fn accept_with(tx: &CommandSender) -> Result<(NodeId, QuicConn), ReliableError> {
    let (reply, rx) = oneshot::channel();
    tx.send(Command::Accept { reply })
        .await
        .map_err(|_| ReliableError::Closed)?;
    let mut wait = AcceptWait {
        tx: tx.clone(),
        rx: Some(rx),
    };
    let ConnTicket { key, peer } = wait.recv().await?;
    Ok((
        peer,
        handle_connection(tx.clone(), ConnTicket { key, peer }),
    ))
}

/// An accept reply wait that returns an unread hand-off on drop.
///
/// Dropping the accept future after the owner sent the ticket would
/// otherwise lose that connection; the guard sends it back instead.
struct AcceptWait {
    tx: CommandSender,
    rx: Option<oneshot::Receiver<Result<ConnTicket, ReliableError>>>,
}

impl AcceptWait {
    async fn recv(&mut self) -> Result<ConnTicket, ReliableError> {
        let Some(rx) = self.rx.as_mut() else {
            return Err(ReliableError::Closed);
        };
        let result = rx.await.map_err(|_| ReliableError::Closed);
        self.rx = None;
        result?
    }
}

impl Drop for AcceptWait {
    fn drop(&mut self) {
        let Some(mut rx) = self.rx.take() else {
            return;
        };
        rx.close();
        if let Ok(Ok(ticket)) = rx.try_recv() {
            let conn = ticket.key;
            // A full command queue cannot take the requeue; refusing the
            // connection is the fallback so it never stays open unserved.
            // Both are best effort, as every synchronous close is.
            if self.tx.try_send(Command::Requeue { conn }).is_err() {
                let _unused = self.tx.try_send(Command::Close {
                    conn,
                    reason: CloseReason::Refused,
                });
            }
        }
    }
}

async fn shutdown_with(tx: &CommandSender) {
    let (reply, rx) = oneshot::channel();
    if tx.send(Command::Shutdown { reply }).await.is_ok() {
        let _unused = rx.await;
    }
}

/// The owner object exposes exactly the cloneable facade's contract surface:
/// both are thin command senders over the same channel, so the owner
/// delegates rather than duplicating the command logic.
impl<L> ReliableTransport for ReliableQuic<L>
where
    L: PeerLink,
{
    type Conn = QuicConn;

    fn connect(
        &self,
        peer: NodeId,
    ) -> impl std::future::Future<Output = Result<Self::Conn, ReliableError>> + Send {
        let handle = self.handle();
        async move { handle.connect(peer).await }
    }

    fn accept(
        &self,
    ) -> impl std::future::Future<Output = Result<(NodeId, Self::Conn), ReliableError>> + Send {
        let handle = self.handle();
        async move { handle.accept().await }
    }

    fn local_id(&self) -> NodeId {
        self.core.link.local_id()
    }

    fn shutdown(&self) -> impl std::future::Future<Output = ()> + Send {
        let handle = self.handle();
        async move { handle.shutdown().await }
    }

    fn network_changed(&self) {
        self.network_changed.set();
        self.tx.wake();
    }
}

impl ReliableTransport for ReliableQuicHandle {
    type Conn = QuicConn;

    fn connect(
        &self,
        peer: NodeId,
    ) -> impl std::future::Future<Output = Result<Self::Conn, ReliableError>> + Send {
        let tx = self.tx.clone();
        let local = self.local;
        async move {
            if peer == local {
                Err(ReliableError::Refused)
            } else {
                connect_with(&tx, peer).await
            }
        }
    }

    fn accept(
        &self,
    ) -> impl std::future::Future<Output = Result<(NodeId, Self::Conn), ReliableError>> + Send {
        let tx = self.tx.clone();
        async move { accept_with(&tx).await }
    }

    fn local_id(&self) -> NodeId {
        self.local
    }

    fn shutdown(&self) -> impl std::future::Future<Output = ()> + Send {
        let tx = self.tx.clone();
        async move { shutdown_with(&tx).await }
    }

    fn network_changed(&self) {
        self.network_changed.set();
        self.tx.wake();
    }
}
