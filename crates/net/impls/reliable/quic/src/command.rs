use bytes::Bytes;
use lattice_link_contract::NodeId;
use lattice_reliable_contract::{CloseReason, ReliableError};
use quinn_proto::StreamId;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use tokio::sync::mpsc::{self, Sender};
use tokio::sync::oneshot;

/// Coalesced command-submission activity signal for the single owner driver.
///
/// The one-slot bounded channel is a binary wake signal: a full
/// slot already means the owner must pump, so losing additional notifications
/// is harmless. Command processing itself remains owned by the sans-IO core.
#[derive(Debug, Clone)]
pub(crate) struct CommandActivity {
    tx: SyncSender<()>,
}

impl CommandActivity {
    pub(crate) fn new() -> (Self, Receiver<()>) {
        let (tx, rx) = sync_channel(1);
        (Self { tx }, rx)
    }

    fn note(&self) {
        match self.tx.try_send(()) {
            Ok(()) | Err(TrySendError::Full(())) | Err(TrySendError::Disconnected(())) => {}
        }
    }
}

/// Bounded command sender which records every accepted command for owner wakeup.
#[derive(Debug, Clone)]
pub(crate) struct CommandSender {
    tx: Sender<Command>,
    activity: CommandActivity,
}

impl CommandSender {
    pub(crate) fn new(tx: Sender<Command>, activity: CommandActivity) -> Self {
        Self { tx, activity }
    }

    pub(crate) async fn send(&self, command: Command) -> Result<(), Command> {
        match self.tx.send(command).await {
            Ok(()) => {
                self.activity.note();
                Ok(())
            }
            Err(error) => Err(error.0),
        }
    }

    pub(crate) fn try_send(&self, command: Command) -> Result<(), Command> {
        match self.tx.try_send(command) {
            Ok(()) => {
                self.activity.note();
                Ok(())
            }
            Err(mpsc::error::TrySendError::Full(command))
            | Err(mpsc::error::TrySendError::Closed(command)) => Err(command),
        }
    }
}

/// Opaque connection key used between handles and the owner core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ConnKey(pub(crate) u64);

/// Opaque stream key used between handles and the owner core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct StreamKey {
    pub(crate) conn: ConnKey,
    pub(crate) id: StreamId,
}

pub(crate) type Reply<T> = oneshot::Sender<Result<T, ReliableError>>;

/// Result of a successful connect or accept.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ConnTicket {
    pub(crate) key: ConnKey,
    pub(crate) peer: NodeId,
}

/// One command from a facade handle to the single owner core.
#[derive(Debug)]
pub(crate) enum Command {
    Connect {
        peer: NodeId,
        reply: Reply<ConnTicket>,
    },
    Accept {
        reply: Reply<ConnTicket>,
    },
    /// A connection handed to an accept waiter that was dropped before it
    /// read the hand-off; it goes back to the front of the accept queue.
    Requeue {
        conn: ConnKey,
    },
    OpenBi {
        conn: ConnKey,
        reply: Reply<StreamKey>,
    },
    AcceptBi {
        conn: ConnKey,
        reply: Reply<StreamKey>,
    },
    Write {
        stream: StreamKey,
        bytes: Bytes,
        reply: Reply<()>,
    },
    Read {
        stream: StreamKey,
        len: usize,
        reply: Reply<Option<Bytes>>,
    },
    Finish {
        stream: StreamKey,
    },
    Reset {
        stream: StreamKey,
    },
    Close {
        conn: ConnKey,
        reason: CloseReason,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}
