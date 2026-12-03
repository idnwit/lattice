//! The views' end of the connectivity owner's queue (architecture.md › Ownership).
//!
//! Commands reach the owner in the order the user gave them. When the bounded queue is
//! full, they wait in a short line on the engine thread: one entry per setting and action,
//! so a newer value replaces an older one ([`coalesce`]). One task at a time drains that
//! line into the queue, awaiting room: no command jumps ahead of another.

use std::collections::VecDeque;

use nsh_core::prelude::*;
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;

use super::core::ConnCmd;
use crate::settings::model::Key;

/// What one waiting command stands for: a newer one of the same slot replaces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Relay(lattice_deck_core::Scope),
    Direct(lattice_deck_core::Scope),
    Test,
    Repin,
    ClearErrors,
}

fn slot(cmd: &ConnCmd) -> Slot {
    match cmd {
        ConnCmd::Relay(scope, _) | ConnCmd::Reset(scope, Key::Relay) => Slot::Relay(*scope),
        ConnCmd::Direct(scope, _) | ConnCmd::Reset(scope, Key::Direct) => Slot::Direct(*scope),
        ConnCmd::Test => Slot::Test,
        ConnCmd::Repin => Slot::Repin,
        ConnCmd::ClearErrors => Slot::ClearErrors,
    }
}

/// Adds `cmd` at the end of `line`, dropping an older command of its slot: the line holds
/// at most one per slot, so it stays bounded.
pub(crate) fn coalesce(line: &mut VecDeque<ConnCmd>, cmd: ConnCmd) {
    let at = slot(&cmd);
    line.retain(|c| slot(c) != at);
    line.push_back(cmd);
}

/// Commands waiting for room in the queue.
#[derive(Default)]
struct Waiting {
    line: VecDeque<ConnCmd>,
    /// A task drains `line`.
    draining: bool,
}

/// The views' end of the queue. `Clone`.
#[derive(Clone)]
pub(crate) struct ConnTx {
    tx: mpsc::Sender<ConnCmd>,
    waiting: Stored<Waiting>,
    /// The deck root's owner: the draining task runs under it.
    owner: Owner,
}

impl ConnTx {
    /// The sending end of `tx`, under the current owner.
    pub(crate) fn new(tx: mpsc::Sender<ConnCmd>) -> Self {
        Self {
            tx,
            waiting: stored(Waiting::default()),
            owner: Owner::current(),
        }
    }

    /// Sends `cmd` now, or after the commands waiting before it. Once the owner ended (no
    /// data dir), the command is dropped.
    pub(crate) fn send(&self, cmd: ConnCmd) {
        let cmd = if self.waiting.with(|w| w.line.is_empty() && !w.draining) {
            match self.tx.try_send(cmd) {
                Ok(()) => return,
                Err(TrySendError::Full(cmd)) => cmd,
                Err(TrySendError::Closed(_)) => {
                    return tracing::debug!("connectivity owner gone; command dropped");
                }
            }
        } else {
            cmd
        };
        let start = self.waiting.with(|w| {
            coalesce(&mut w.line, cmd);
            !std::mem::replace(&mut w.draining, true)
        });
        if start {
            let (tx, waiting) = (self.tx.clone(), self.waiting);
            self.owner.run(|| spawn(drain(tx, waiting)));
        }
    }
}

/// Moves the waiting commands into the queue in order, each as room frees up.
async fn drain(tx: mpsc::Sender<ConnCmd>, waiting: Stored<Waiting>) {
    loop {
        let Ok(permit) = tx.reserve().await else {
            tracing::debug!("connectivity owner gone; waiting commands dropped");
            return;
        };
        let next = waiting.try_with(|w| {
            let next = w.line.pop_front();
            w.draining = next.is_some();
            next
        });
        match next.flatten() {
            Some(cmd) => permit.send(cmd),
            None => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use lattice_deck_core::Scope;

    use super::*;

    /// The line keeps one command per slot, the newest last; a reset is its key's slot.
    #[test]
    fn a_newer_command_replaces_its_slot_and_goes_last() {
        let mut line = VecDeque::new();
        let cmds = [
            ConnCmd::Relay(Scope::User, "udp://a.example.com:7400".to_owned()),
            ConnCmd::Direct(Scope::User, false),
            ConnCmd::Test,
            ConnCmd::Reset(Scope::User, Key::Relay),
            ConnCmd::Direct(Scope::Device, true),
            ConnCmd::Direct(Scope::User, true),
        ];
        for cmd in cmds {
            coalesce(&mut line, cmd);
        }
        let want = [
            ConnCmd::Test,
            ConnCmd::Reset(Scope::User, Key::Relay),
            ConnCmd::Direct(Scope::Device, true),
            ConnCmd::Direct(Scope::User, true),
        ];
        assert_eq!(line.into_iter().collect::<Vec<_>>(), want);
    }
}
