//! Asking a running relay loop for its read-only snapshot (RB-28).

use lattice_relay_proto::WorkerStatus;
use tokio::sync::{mpsc, oneshot};

/// Where the loop sends one snapshot.
pub(crate) type SnapshotReply<P> = oneshot::Sender<Vec<WorkerStatus<P>>>;

/// Asks the relay loop for a snapshot. At most one request waits; further askers wait their
/// turn outside the loop.
#[derive(Debug, Clone)]
pub struct SnapshotRequests<P> {
    sender: mpsc::Sender<SnapshotReply<P>>,
}

impl<P> SnapshotRequests<P> {
    /// The workers and clients right now, or `None` once the loop has ended.
    pub async fn snapshot(&self) -> Option<Vec<WorkerStatus<P>>> {
        let (reply, answer) = oneshot::channel();
        self.sender.send(reply).await.ok()?;
        answer.await.ok()
    }
}

/// The loop's side of [`SnapshotRequests`].
#[derive(Debug)]
pub(crate) struct SnapshotQueue<P> {
    // Kept so the channel stays open and `next` waits instead of ending.
    sender: mpsc::Sender<SnapshotReply<P>>,
    receiver: mpsc::Receiver<SnapshotReply<P>>,
}

impl<P> SnapshotQueue<P> {
    pub(crate) fn new() -> Self {
        let (sender, receiver) = mpsc::channel(1);
        Self { sender, receiver }
    }

    pub(crate) fn requests(&self) -> SnapshotRequests<P> {
        SnapshotRequests {
            sender: self.sender.clone(),
        }
    }

    /// The next request; pending while there is none.
    pub(crate) async fn next(&mut self) -> SnapshotReply<P> {
        match self.receiver.recv().await {
            Some(reply) => reply,
            None => std::future::pending().await,
        }
    }
}
