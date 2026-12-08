//! The link task's command queue (specs/core/01-connectivity.md, rule 12a; architecture.md ›
//! Ownership: no locks).
//!
//! The views hold [`CmdTx`]; the link task owns [`Cmds`]. Views send from NSH callbacks on the
//! engine thread, which must never block. So every send is a `try_send` on a bounded `mpsc` of
//! [`CMD_QUEUE`] commands, and each command kind settles a full queue its own way:
//!
//! | Command | On a full queue |
//! |---|---|
//! | `create`, `close`, worker switch | [`CmdTx::send_or_later`]: a task under the root's owner waits for room. Never lost; a pane stays `creating` or `closing` meanwhile |
//! | Input, resize, `Dismiss` | Dropped with a warning. A dropped resize is fixed only by the next resize |
//! | OS change | Never queued: the [`OsSeen`] latch. Changes the link task has not read yet coalesce into one `NetworkChanged` |
//!
//! Queued commands keep their order. The latch is a `watch` handle-to-owner signal
//! (architecture.md › Ownership rule 4): views write it only through `send_if_modified`, and
//! only the link task reads it.

use lattice_app::view::UiEvent;
use lattice_deck_core::PairedWorker;
use nsh_core::prelude::*;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, watch};

use crate::instances::InstanceCmd;
use crate::os::{OsSeen, Seen};

/// Commands the queue holds (specs/core/01-connectivity.md, rule 12a).
pub(crate) const CMD_QUEUE: usize = 256;

/// What the link task does next.
#[derive(Debug)]
pub(crate) enum Cmd {
    /// A pane's instance command.
    Instance(InstanceCmd),
    /// Link to this worker instead: newly paired, or picked on the rail.
    Worker(PairedWorker),
    /// `Dismiss` on the input notice of instance `iid`.
    Dismiss(u64),
    /// The OS reported a network change or a wake ([`OsSeen`] latch).
    NetworkChanged,
}

/// The views' end of the queue. `Clone`.
#[derive(Clone)]
pub(crate) struct CmdTx {
    tx: mpsc::Sender<Cmd>,
    #[cfg_attr(
        all(not(target_os = "macos"), not(test)),
        expect(
            dead_code,
            reason = "only the macOS OS effect feeds it (os.rs); iOS: M2.7"
        )
    )]
    os: watch::Sender<OsSeen>,
}

/// The link task's end of the queue and of the OS latch.
pub(crate) struct Cmds {
    rx: mpsc::Receiver<Cmd>,
    os: watch::Receiver<OsSeen>,
    /// The OS change count the link task acted on last.
    changes: u64,
}

/// A new queue of [`CMD_QUEUE`] commands.
pub(crate) fn queue() -> (CmdTx, Cmds) {
    bounded(CMD_QUEUE)
}

fn bounded(capacity: usize) -> (CmdTx, Cmds) {
    let (tx, rx) = mpsc::channel(capacity);
    let (os_tx, os) = watch::channel(OsSeen::default());
    let cmds = Cmds { rx, os, changes: 0 };
    (CmdTx { tx, os: os_tx }, cmds)
}

impl CmdTx {
    /// Sends `cmd` now; on a full queue, from a task under `owner` that waits for room
    /// (`create`, `close`, worker switch: never lost). `unsent` hears `cmd` back once the link
    /// task ended.
    pub(crate) fn send_or_later(&self, owner: Owner, cmd: Cmd, unsent: impl FnOnce(Cmd) + 'static) {
        match self.tx.try_send(cmd) {
            Ok(()) => {}
            Err(TrySendError::Full(cmd)) => self.send_later(owner, cmd, unsent),
            Err(TrySendError::Closed(cmd)) => unsent(cmd),
        }
    }

    fn send_later(&self, owner: Owner, cmd: Cmd, unsent: impl FnOnce(Cmd) + 'static) {
        tracing::debug!("command queue full; waiting for room");
        let tx = self.clone();
        owner.run(|| {
            spawn(async move {
                if let Err(cmd) = tx.send(cmd).await {
                    unsent(cmd);
                }
            });
        });
    }

    /// Waits for room, then sends `cmd`. `Err` gives it back once the link task ended.
    async fn send(&self, cmd: Cmd) -> Result<(), Cmd> {
        self.tx.send(cmd).await.map_err(|e| e.0)
    }

    /// A UI event for the viewer of `iid`. Dropped on a full queue (rule 12a).
    pub(crate) fn event(&self, iid: u64, event: UiEvent) {
        self.drop_on_full(
            iid,
            "event",
            Cmd::Instance(InstanceCmd::Event { iid, event }),
        );
    }

    /// `Dismiss` on the notice of `iid`. Dropped on a full queue: the notice stays up.
    pub(crate) fn dismiss(&self, iid: u64) {
        self.drop_on_full(iid, "dismiss", Cmd::Dismiss(iid));
    }

    /// `try_send`; a full queue drops `cmd`. The log names its kind, never its payload.
    fn drop_on_full(&self, iid: u64, kind: &'static str, cmd: Cmd) {
        match self.tx.try_send(cmd) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => tracing::warn!(iid, kind, "command queue full; dropped"),
            Err(TrySendError::Closed(_)) => tracing::debug!("link task gone; command dropped"),
        }
    }

    /// What the OS reports now. The latch keeps it and counts the changes.
    #[cfg_attr(
        all(not(target_os = "macos"), not(test)),
        expect(
            dead_code,
            reason = "only the macOS OS effect feeds it (os.rs); iOS: M2.7"
        )
    )]
    pub(crate) fn os(&self, now: Seen) {
        // `seen` sets `last` even when it returns false (the first value, no notify): tokio
        // allows that, and only the link task reads it (architecture.md › Ownership rule 4).
        self.os.send_if_modified(|os| crate::os::seen(os, now));
    }
}

impl Cmds {
    /// The next command: queued ones in order, OS changes in between. `None` once every
    /// [`CmdTx`] dropped. Cancel safe: nothing is read across an await.
    pub(crate) async fn recv(&mut self) -> Option<Cmd> {
        loop {
            tokio::select! {
                cmd = self.rx.recv() => return cmd,
                Ok(()) = self.os.changed() => if let Some(cmd) = self.network() {
                    return Some(cmd);
                },
            }
        }
    }

    fn network(&mut self) -> Option<Cmd> {
        let changes = self.os.borrow_and_update().changes();
        (changes != self.changes).then(|| {
            self.changes = changes;
            Cmd::NetworkChanged
        })
    }
}

#[cfg(test)]
mod tests;
