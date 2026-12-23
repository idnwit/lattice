//! The pairing service of a running node: one thread owns the [`PinBook`],
//! sleeps until the next command or deadline, and answers [`PairingHandle`]s.

use crate::control::{ControlError, ControlServer, DataDirLock};
use crate::error::LivePinError;
use crate::live_pin::LivePinSubmitter;
use crate::pin_book::{AddError, InviteError, InviteOutcome, PinBook, PinInstaller, PinStates};
use lattice_link_contract::{Chain, NodeId, PairingProof, PairingSecret, PeerName};
use lattice_pairing::PeerPin;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// Commands and connection notices waiting for the pairing thread.
pub(crate) const PAIRING_QUEUE: usize = 64;

/// The answer to opening an invite: its id and payload.
type Opened = Result<(u64, String), InviteError>;

pub(crate) enum Message {
    Add(PeerPin, SyncSender<Result<(), AddError>>),
    Cancel(NodeId, SyncSender<()>),
    Open(SyncSender<InviteOutcome>, SyncSender<Opened>),
    Close(u64),
    /// The connectivity accepted a peer for the invite.
    Accepted(NodeId, PeerName),
    /// A connection this node opened or accepted.
    Connected(NodeId),
    /// The new connection after a peer answered this node's proof.
    Reconnected(NodeId),
    Stop,
}

/// Tells the pairing thread about authenticated connections.
#[derive(Clone)]
pub(crate) struct ConnectedNotice(SyncSender<Message>);

impl ConnectedNotice {
    /// The notice end and the queue a later [`PairingService`] drains.
    pub(crate) fn channel() -> (Self, Receiver<Message>) {
        let (tx, rx) = sync_channel(PAIRING_QUEUE);
        (Self(tx), rx)
    }

    /// Never blocks. A node without the service drops the notice: nothing
    /// there waits for it.
    pub(crate) fn connected(&self, peer: NodeId) {
        self.send(Message::Connected(peer));
    }

    /// Like [`Self::connected`], for an accepted invite.
    pub(crate) fn accepted(&self, peer: NodeId, name: PeerName) {
        self.send(Message::Accepted(peer, name));
    }

    /// Like [`Self::connected`], for the connection after an answered proof.
    pub(crate) fn reconnected(&self, peer: NodeId) {
        self.send(Message::Reconnected(peer));
    }

    fn send(&self, message: Message) {
        match self.0.try_send(message) {
            Ok(()) | Err(_) => {}
        }
    }
}

/// Clonable access to the pins added to a running node. Every call blocks
/// until the pairing thread did the work.
#[derive(Clone)]
pub struct PairingHandle {
    tx: SyncSender<Message>,
    states: watch::Receiver<PinStates>,
}

impl PairingHandle {
    /// Installs `pin` as pending; see [`PinBook::add`].
    ///
    /// # Errors
    ///
    /// Why the add did not take effect; `node.closed` after shutdown.
    pub fn add(&self, pin: PeerPin) -> Result<(), AddError> {
        let (reply, answer) = sync_channel(1);
        let closed = || AddError::Rejected(LivePinError::Closed);
        self.tx
            .send(Message::Add(pin, reply))
            .map_err(|_| closed())?;
        answer.recv().map_err(|_| closed())?
    }

    /// Ends a pending attempt to reach `peer` and puts an earlier pin back;
    /// see [`PinBook::cancel`]. Without one it does nothing.
    pub fn cancel(&self, peer: NodeId) {
        let (reply, done) = sync_channel(1);
        // Err: the node has shut down, and every attempt ended with it.
        if self.tx.send(Message::Cancel(peer, reply)).is_ok() {
            done.recv().ok();
        }
    }

    /// Opens the worker's one-time invite; dropping the returned value ends it.
    ///
    /// # Errors
    ///
    /// Why no invite was opened.
    pub fn open_invite(&self) -> Result<OpenInvite, InviteError> {
        let (outcome_tx, outcome) = sync_channel(1);
        let (reply, answer) = sync_channel(1);
        self.tx
            .send(Message::Open(outcome_tx, reply))
            .map_err(|_| InviteError::Closed)?;
        let (id, payload) = answer.recv().map_err(|_| InviteError::Closed)??;
        Ok(OpenInvite {
            payload,
            id,
            outcome,
            tx: self.tx.clone(),
        })
    }

    /// Every change of a pin's state, for a UI.
    #[must_use]
    pub fn states(&self) -> watch::Receiver<PinStates> {
        self.states.clone()
    }
}

/// An open invite and the way to learn how it ends.
pub struct OpenInvite {
    payload: String,
    id: u64,
    outcome: Receiver<InviteOutcome>,
    tx: SyncSender<Message>,
}

impl OpenInvite {
    /// The payload to show the user, secret included.
    #[must_use]
    pub fn payload(&self) -> &str {
        &self.payload
    }

    /// How the invite ended; `None` while it is open. A node that shut down
    /// reports [`InviteError::Closed`].
    ///
    /// # Errors
    ///
    /// The node shut down before the invite ended.
    pub(crate) fn try_outcome(&self) -> Result<Option<InviteOutcome>, InviteError> {
        match self.outcome.try_recv() {
            Ok(outcome) => Ok(Some(outcome)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(InviteError::Closed),
        }
    }

    /// Waits for the end, at most `timeout`.
    ///
    /// # Errors
    ///
    /// The node shut down before the invite ended.
    pub fn wait(&self, timeout: Duration) -> Result<Option<InviteOutcome>, InviteError> {
        match self.outcome.recv_timeout(timeout) {
            Ok(outcome) => Ok(Some(outcome)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(InviteError::Closed),
        }
    }
}

impl Drop for OpenInvite {
    fn drop(&mut self) {
        // Err: the node has shut down, and the invite with it.
        self.tx.send(Message::Close(self.id)).ok();
    }
}

/// Installs into the transport owner over the live-pin queue.
struct TransportInstaller(LivePinSubmitter);

impl PinInstaller for TransportInstaller {
    fn install(
        &mut self,
        peer: NodeId,
        chains: Vec<Chain>,
        proof: Option<PairingProof>,
    ) -> Result<(), LivePinError> {
        self.0.submit(peer, chains, proof)
    }

    fn remove(&mut self, peer: NodeId) {
        self.0.remove(peer);
    }

    fn keep(&mut self, peer: NodeId) {
        self.0.keep(peer);
    }

    fn invite(&mut self, secret: Option<PairingSecret>) {
        self.0.invite(secret);
    }
}

/// Everything a running node's pairing service is built from.
pub(crate) struct ServiceParts<'a> {
    pub(crate) data_dir: &'a Path,
    pub(crate) connect_ttl: Duration,
    pub(crate) invite_ttl: Duration,
    pub(crate) lock: DataDirLock,
    pub(crate) live_pins: LivePinSubmitter,
    pub(crate) notice: ConnectedNotice,
    pub(crate) inbox: Receiver<Message>,
}

/// The pairing thread and the control socket of one running node.
pub(crate) struct PairingService {
    handle: PairingHandle,
    owner: Option<JoinHandle<()>>,
    server: ControlServer,
    _lock: DataDirLock,
}

impl PairingService {
    pub(crate) fn start(parts: ServiceParts<'_>) -> Result<Self, ControlError> {
        let installer = TransportInstaller(parts.live_pins);
        let book = PinBook::new(parts.data_dir.into(), parts.connect_ttl, installer)
            .with_invite_ttl(parts.invite_ttl);
        let handle = PairingHandle {
            tx: parts.notice.0,
            states: book.states(),
        };
        // Bound before the thread starts, so a failure leaves no thread.
        let server = ControlServer::start(parts.data_dir, handle.clone())?;
        let inbox = parts.inbox;
        let owner = thread::Builder::new()
            .name("lattice-pairing".to_owned())
            .spawn(move || run(book, &inbox))
            .map_err(ControlError::Io)?;
        Ok(Self {
            handle,
            owner: Some(owner),
            server,
            _lock: parts.lock,
        })
    }

    pub(crate) fn handle(&self) -> PairingHandle {
        self.handle.clone()
    }

    /// Stops the owner, then the socket. Returns whether both ended cleanly.
    pub(crate) fn stop(&mut self) -> bool {
        let mut clean = true;
        if let Some(owner) = self.owner.take() {
            clean &= self.handle.tx.send(Message::Stop).is_ok();
            clean &= owner.join().is_ok();
        }
        self.server.stop() && clean
    }
}

/// Serves commands and expiries until `Stop`; never wakes on a tick.
fn run<I: PinInstaller>(mut book: PinBook<I>, inbox: &Receiver<Message>) {
    loop {
        let first = match book.next_deadline() {
            Some(deadline) => {
                match inbox.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(message) => Some(message),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            None => match inbox.recv() {
                Ok(message) => Some(message),
                Err(_) => return,
            },
        };
        // Every queued connection counts before anything expires.
        for message in first
            .into_iter()
            .chain(inbox.try_iter().take(PAIRING_QUEUE))
        {
            if !apply(&mut book, message) {
                return;
            }
        }
        book.expire(Instant::now());
    }
}

/// Applies one message to the book; `false` stops the thread. A reply that
/// cannot be delivered means the caller is gone.
fn apply<I: PinInstaller>(book: &mut PinBook<I>, message: Message) -> bool {
    match message {
        Message::Add(pin, reply) => {
            reply.send(book.add(Instant::now(), pin)).ok();
        }
        Message::Cancel(peer, done) => {
            book.cancel(peer);
            done.send(()).ok();
        }
        Message::Open(outcome, reply) => {
            reply.send(book.open_invite(Instant::now(), outcome)).ok();
        }
        Message::Close(id) => book.close_invite(id),
        Message::Accepted(peer, name) => book.accepted(peer, name),
        Message::Connected(peer) => book.noticed(peer),
        Message::Reconnected(peer) => book.connected(peer),
        Message::Stop => return false,
    }
    true
}
