//! Commands to the invite's owner (specs/01-pairing.md, rule 3a; architecture.md › Ownership).
//!
//! [`serve_pairings`](super::serve_pairings) owns the deck's one invite. Every other task
//! reaches it through [`Invites`]: a command on a bounded queue, a oneshot for the reply.

use lattice_sync_proto::Contact;
use tokio::sync::{mpsc, oneshot};

use crate::invite::PendingInvite;

/// Invite commands queued to the owner at once (specs/01-pairing.md, rule 3a; proposed).
pub const INVITE_COMMANDS: usize = 4;

/// The invite's owner ended: [`serve_pairings`](super::serve_pairings) returned or was
/// dropped. No command can reach the invite any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("pairing endpoint gone")]
pub struct PairingGone;

impl PairingGone {
    /// Stable code for logs and the invite dialog.
    pub fn code(&self) -> &'static str {
        "deck.pairing_endpoint"
    }
}

/// A change to the current invite (specs/01-pairing.md, rules 2–3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InviteChange {
    /// The deck has a contact: [`PendingInvite::registered`].
    Registered(Contact),
    /// A relay id error: [`PendingInvite::relay_failed`] with its code.
    RelayFailed(String),
    /// `INVITE_TTL` passed: [`PendingInvite::expire`].
    Expire,
}

impl InviteChange {
    fn apply(self, invite: &mut PendingInvite) {
        match self {
            Self::Registered(contact) => invite.registered(contact),
            Self::RelayFailed(code) => invite.relay_failed(&code),
            Self::Expire => invite.expire(),
        }
    }
}

/// One command to the owner, with its reply.
pub(super) enum Command {
    /// Replaces the invite.
    Set(PendingInvite, oneshot::Sender<()>),
    /// Applies the change, if any, to the invite, if any; replies with the invite after it.
    Change(Option<InviteChange>, oneshot::Sender<Option<PendingInvite>>),
}

impl Command {
    /// Runs this command on the owner's `slot`.
    pub(super) fn apply(self, slot: &mut Option<PendingInvite>) {
        match self {
            Self::Set(invite, reply) => {
                *slot = Some(invite);
                answer(reply, ());
            }
            Self::Change(change, reply) => {
                if let (Some(invite), Some(change)) = (slot.as_mut(), change) {
                    change.apply(invite);
                }
                answer(reply, slot.clone());
            }
        }
    }
}

/// Sends a reply. It fails only when the caller stopped waiting: the command applied anyway.
fn answer<T>(reply: oneshot::Sender<T>, value: T) {
    if reply.send(value).is_err() {
        tracing::debug!("invite command reply unread: its caller stopped waiting");
    }
}

/// A handle to the deck's invite, held by the invite task. `Clone`.
///
/// Each call queues one command and waits for its reply. A full queue makes it wait for
/// room. Once the owner ended, every call returns [`PairingGone`] at once.
#[derive(Debug, Clone)]
pub struct Invites {
    tx: mpsc::Sender<Command>,
}

impl Invites {
    pub(super) fn new(tx: mpsc::Sender<Command>) -> Self {
        Self { tx }
    }

    /// Replaces the invite. The old secret stops working at once (rule 3): a request in
    /// flight is checked against the new invite.
    ///
    /// # Errors
    ///
    /// [`PairingGone`] once the owner ended.
    pub async fn set(&self, invite: PendingInvite) -> Result<(), PairingGone> {
        self.ask(|reply| Command::Set(invite, reply)).await
    }

    /// Applies `change` to the invite; returns the invite after it, `None` with no invite.
    ///
    /// # Errors
    ///
    /// [`PairingGone`] once the owner ended.
    pub async fn change(&self, change: InviteChange) -> Result<Option<PendingInvite>, PairingGone> {
        self.ask(|reply| Command::Change(Some(change), reply)).await
    }

    /// Test hook: a copy of the current invite, `None` with no invite.
    #[cfg(test)]
    pub(super) async fn read(&self) -> Result<Option<PendingInvite>, PairingGone> {
        self.ask(|reply| Command::Change(None, reply)).await
    }

    /// Test hook: free slots in the command queue.
    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        self.tx.capacity()
    }

    /// Queues one command, waiting for room, then waits for its reply. A dropped owner
    /// drops the queue and every reply sender in it, so neither wait outlives it.
    async fn ask<R>(
        &self,
        command: impl FnOnce(oneshot::Sender<R>) -> Command,
    ) -> Result<R, PairingGone> {
        let (reply, answer) = oneshot::channel();
        self.tx
            .send(command(reply))
            .await
            .map_err(|_| PairingGone)?;
        answer.await.map_err(|_| PairingGone)
    }
}
