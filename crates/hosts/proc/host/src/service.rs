//! Startup snapshots, live journal subscriptions, and asynchronous journal
//! close driven over the daemon client.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::thread;
use std::time::Duration;

use lattice_proc_client::{ClientError, ProcClient};
use lattice_proc_ipc::{CloseMode, ErrorCode, JournalId, JournalInfo, Offset, Reply};
use tokio::sync::mpsc;

use crate::error::ProcHostError;
use crate::iid::iid_from_journal;
use crate::snapshot::{EntrySnapshot, EntrySnapshotKind, RecoverySnapshot};
use crate::snapshot_reader::snapshot_journal;

/// One streamed live journal event for an instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcEvent {
    /// One `Entry` record in sequence order.
    Entry {
        /// Instance id text.
        iid: String,
        /// Source journal.
        journal: JournalId,
        /// Record sequence number.
        seq: u64,
        /// Source process id.
        proc: u64,
        /// Source process epoch.
        epoch: u64,
        /// Entry payload.
        kind: EntrySnapshotKind,
    },
    /// One stream `Gap` marker.
    Gap {
        /// Instance id text.
        iid: String,
        /// Source journal.
        journal: JournalId,
        /// Oldest offset still retained.
        new_start: u64,
    },
}

/// One message from a subscription or close worker thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcMessage {
    /// A streamed entry or gap.
    Event(ProcEvent),
    /// A live subscription connection ended or failed.
    Disconnected {
        /// Instance id text.
        iid: String,
    },
    /// A subscription could not attach to its journal; retry later.
    SubscriptionUnavailable {
        /// Instance id text.
        iid: String,
    },
    /// An asynchronous journal close/wait/drop finished.
    Closed {
        /// Instance id text.
        iid: String,
        /// Whether close, wait, and drop all succeeded.
        ok: bool,
    },
}

struct ServiceItem {
    message: ProcMessage,
    next_offset: Option<(String, u64)>,
}

/// Single-owner daemon service bound to one daemon socket.
pub struct ProcService {
    socket: PathBuf,
    control: ProcClient,
    sender: mpsc::Sender<ServiceItem>,
    receiver: mpsc::Receiver<ServiceItem>,
    pending: Option<ProcMessage>,
    subscriptions: BTreeMap<String, SyncSender<()>>,
    next_offsets: BTreeMap<String, u64>,
}

impl ProcService {
    /// Connects the startup control client, performs `Hello`, and creates the
    /// bounded event channel (`capacity` zero is treated as one).
    ///
    /// # Errors
    ///
    /// The daemon socket or handshake is unavailable.
    pub fn connect(socket: PathBuf, capacity: usize) -> Result<Self, ProcHostError> {
        let control = ProcClient::connect(&socket).map_err(ProcHostError::Client)?;
        let (sender, receiver) = mpsc::channel(capacity.max(1));
        Ok(Self {
            socket,
            control,
            sender,
            receiver,
            pending: None,
            subscriptions: BTreeMap::new(),
            next_offsets: BTreeMap::new(),
        })
    }

    /// The socket path this service connects to.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    fn list_journals(&mut self) -> Result<Vec<JournalInfo>, ProcHostError> {
        self.control.list().map_err(ProcHostError::Client)
    }

    /// Reads one snapshot per existing journal, keyed by 32-hex instance id.
    ///
    /// # Errors
    ///
    /// Control list failure, per-journal snapshot failure, or timeout.
    pub fn recovery_snapshots(
        &mut self,
    ) -> Result<BTreeMap<String, RecoverySnapshot>, ProcHostError> {
        let journals = self.list_journals()?;
        let mut snapshots = BTreeMap::new();
        for info in &journals {
            let snapshot = snapshot_journal(&self.socket, info)?;
            snapshots.insert(iid_from_journal(&info.journal()), snapshot);
        }
        Ok(snapshots)
    }

    /// Starts a live subscription worker for `journal` from `from_off`.
    ///
    /// # Errors
    ///
    /// The worker thread could not be spawned.
    pub fn subscribe_live(
        &mut self,
        iid: String,
        journal: JournalId,
        from_off: Offset,
    ) -> Result<(), ProcHostError> {
        let path = self.socket.clone();
        let sender = self.sender.clone();
        let (cancel_tx, cancel_rx) = sync_channel(1);
        let worker_iid = iid.clone();
        thread::Builder::new()
            .name("lattice-proc-sub".to_owned())
            .spawn(move || subscribe_worker(path, sender, worker_iid, journal, from_off, cancel_rx))
            .map_err(ProcHostError::Thread)?;
        self.next_offsets.insert(iid.clone(), from_off.raw());
        if let Some(previous) = self.subscriptions.insert(iid, cancel_tx)
            && previous.try_send(()).is_err()
        {
            // The previous worker already exited.
        }
        Ok(())
    }

    /// Requests cancellation of the live subscription for `iid`, if any.
    pub fn cancel_subscription(&mut self, iid: &str) {
        if let Some(cancel) = self.subscriptions.remove(iid)
            && cancel.try_send(()).is_err()
        {
            // The worker already exited.
        }
    }

    /// Starts a worker that closes, waits for, and drops `journal`, then
    /// reports `ProcMessage::Closed`.
    ///
    /// # Errors
    ///
    /// The worker thread could not be spawned.
    pub fn close_journal_async(
        &self,
        iid: String,
        journal: JournalId,
        mode: CloseMode,
    ) -> Result<(), ProcHostError> {
        let path = self.socket.clone();
        let sender = self.sender.clone();
        thread::Builder::new()
            .name("lattice-proc-close".to_owned())
            .spawn(move || close_worker(path, sender, iid, journal, mode))
            .map_err(ProcHostError::Thread)?;
        Ok(())
    }

    /// Next subscribe offset tracked for `iid` after previously delivered
    /// entries or gaps.
    pub fn next_subscribe_offset(&self, iid: &str) -> Option<u64> {
        self.next_offsets.get(iid).copied()
    }

    fn ingest_item(&mut self, item: ServiceItem) -> ProcMessage {
        if let Some((iid, offset)) = item.next_offset {
            self.next_offsets.insert(iid, offset);
        }
        item.message
    }

    /// Resolves when a message is available, buffering it for [`Self::try_recv`].
    pub async fn ready(&mut self) {
        if self.pending.is_some() {
            return;
        }
        if let Some(item) = self.receiver.recv().await {
            self.pending = Some(self.ingest_item(item));
        }
    }

    /// Takes one buffered or immediately available message.
    pub fn try_recv(&mut self) -> Option<ProcMessage> {
        if let Some(message) = self.pending.take() {
            return Some(message);
        }
        self.receiver
            .try_recv()
            .ok()
            .map(|item| self.ingest_item(item))
    }

    /// Peeks the next buffered or immediately available message without
    /// consuming it.
    pub fn peek(&mut self) -> Option<&ProcMessage> {
        if self.pending.is_none()
            && let Ok(item) = self.receiver.try_recv()
        {
            self.pending = Some(self.ingest_item(item));
        }
        self.pending.as_ref()
    }

    /// Consumes the message returned by [`Self::peek`].
    pub fn pop(&mut self) -> Option<ProcMessage> {
        if self.peek().is_some() {
            self.pending.take()
        } else {
            None
        }
    }

    /// Probes the control connection with a bounded list request.
    pub fn ping(&mut self) -> bool {
        self.control.list().is_ok()
    }

    /// Upgrades an active close worker's journal close mode by sending
    /// another daemon `Close`; the daemon keeps the stronger mode and the
    /// existing worker's `Wait` observes the process exit (PR-31).
    ///
    /// # Errors
    ///
    /// The daemon connection or protocol failed.
    pub fn upgrade_close(
        &mut self,
        journal: JournalId,
        mode: CloseMode,
    ) -> Result<(), ProcHostError> {
        self.control
            .close(journal, mode)
            .map_err(ProcHostError::Client)
    }
}

fn subscribe_worker(
    path: PathBuf,
    sender: mpsc::Sender<ServiceItem>,
    iid: String,
    journal: JournalId,
    from_off: Offset,
    cancel: Receiver<()>,
) {
    let Some(mut client) = connect_subscribed(&path, journal, from_off) else {
        notify(&sender, ProcMessage::Disconnected { iid });
        return;
    };
    loop {
        if cancelled(&cancel) {
            return;
        }
        let replies = match client.poll_events(1) {
            Ok(replies) => replies,
            Err(ClientError::Daemon { .. }) => {
                notify(&sender, ProcMessage::SubscriptionUnavailable { iid });
                return;
            }
            Err(_) => {
                notify(&sender, ProcMessage::Disconnected { iid });
                return;
            }
        };
        if let Some(reply) = replies.into_iter().next() {
            if !forward_reply(&sender, &iid, journal, reply) {
                return;
            }
            continue;
        }
        match client.wait_readable(SUB_POLL_SLICE) {
            Ok(_) | Err(ClientError::Timeout) => {}
            Err(_) => {
                notify(&sender, ProcMessage::Disconnected { iid });
                return;
            }
        }
    }
}

const SUB_POLL_SLICE: Duration = Duration::from_millis(20);

fn cancelled(cancel: &Receiver<()>) -> bool {
    match cancel.try_recv() {
        Ok(()) | Err(TryRecvError::Disconnected) => true,
        Err(TryRecvError::Empty) => false,
    }
}

fn connect_subscribed(path: &Path, journal: JournalId, from_off: Offset) -> Option<ProcClient> {
    let mut client = ProcClient::connect(path).ok()?;
    client.subscribe(journal, from_off).ok()?;
    Some(client)
}

fn forward_reply(
    sender: &mpsc::Sender<ServiceItem>,
    iid: &str,
    journal: JournalId,
    reply: Reply,
) -> bool {
    let (message, next_offset) = match reply {
        Reply::Entry {
            journal: got,
            offset,
            seq,
            proc,
            epoch,
            kind,
        } if got == journal => {
            match entry_message(iid, journal, seq.raw(), proc.raw(), epoch.raw(), &kind) {
                Some(message) => (
                    message,
                    Some((iid.to_owned(), offset.raw().saturating_add(1))),
                ),
                None => {
                    notify(
                        sender,
                        ProcMessage::Disconnected {
                            iid: iid.to_owned(),
                        },
                    );
                    return false;
                }
            }
        }
        Reply::Entry { .. } => return true,
        Reply::Gap {
            journal: got,
            new_start,
        } => (
            ProcMessage::Event(ProcEvent::Gap {
                iid: iid.to_owned(),
                journal: got,
                new_start: new_start.raw(),
            }),
            Some((iid.to_owned(), new_start.raw())),
        ),
        _ => {
            notify(
                sender,
                ProcMessage::SubscriptionUnavailable {
                    iid: iid.to_owned(),
                },
            );
            return false;
        }
    };
    sender
        .blocking_send(ServiceItem {
            message,
            next_offset,
        })
        .is_ok()
}

fn entry_message(
    iid: &str,
    journal: JournalId,
    seq: u64,
    proc: u64,
    epoch: u64,
    kind: &lattice_proc_ipc::EntryKind,
) -> Option<ProcMessage> {
    let entry = EntrySnapshot::from_ipc(seq, proc, epoch, kind).ok()?;
    Some(ProcMessage::Event(ProcEvent::Entry {
        iid: iid.to_owned(),
        journal,
        seq: entry.seq(),
        proc: entry.proc(),
        epoch: entry.epoch(),
        kind: entry.kind().clone(),
    }))
}

fn close_worker(
    path: PathBuf,
    sender: mpsc::Sender<ServiceItem>,
    iid: String,
    journal: JournalId,
    mode: CloseMode,
) {
    let ok = match ProcClient::connect(&path) {
        Ok(mut client) => close_wait_drop(&mut client, journal, mode),
        Err(_) => false,
    };
    notify(&sender, ProcMessage::Closed { iid, ok });
}

fn close_wait_drop(client: &mut ProcClient, journal: JournalId, mode: CloseMode) -> bool {
    match client.close(journal, mode) {
        Ok(()) => {}
        Err(ClientError::Daemon {
            code: ErrorCode::NoSuchJournal,
            ..
        }) => return true,
        Err(_) => return false,
    }
    match client.wait_until_exit(journal) {
        Ok(()) => {}
        Err(ClientError::Daemon {
            code: ErrorCode::NoSuchJournal,
            ..
        }) => return true,
        Err(_) => return false,
    }
    match client.drop_journal(journal) {
        Ok(()) => true,
        Err(ClientError::Daemon {
            code: ErrorCode::NoSuchJournal,
            ..
        }) => true,
        Err(_) => false,
    }
}

fn notify(sender: &mpsc::Sender<ServiceItem>, message: ProcMessage) {
    let item = ServiceItem {
        message,
        next_offset: None,
    };
    if sender.blocking_send(item).is_err() {
        // The runtime owner is gone; nothing consumes messages anymore.
    }
}
