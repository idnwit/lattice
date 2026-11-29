//! The deck side of pairing (specs/01-pairing.md, rules 4 and 8–10; D53).
//!
//! [`PairingServer`] holds the deck's one [`PendingInvite`]. [`serve_pairings`] serves its
//! transport: while the invite is `Waiting` it reads one `PairRequest` per connection, at
//! most [`MAX_PAIRING_CONNS`] at once. A valid secret saves the worker, marks the invite
//! `Paired`, and answers `PairOk`; the deck never closes that connection. Anything else is
//! closed as refused at once.
//!
//! No timers here: the caller passes a `PAIR_TIMEOUT` sleep for each connection, so the
//! crate runs on any executor.

use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::Poll;

use lattice_key::NodeId;
use lattice_sync_proto::{
    Contact, Decoded, FrameDecoder, Message, PAIR_FRAME_MAX, PairSecret, encode, one_line_name,
};
use lattice_transport::{CloseReason, Conn, RecvStream, SendStream, Transport, TransportError};

use crate::invite::PendingInvite;

/// Pairing connections served at once (specs/01-pairing.md, rule 4; proposed).
pub const MAX_PAIRING_CONNS: usize = 8;

/// Bytes read from a pairing stream per call.
const READ_CHUNK: usize = 4 * 1024;

/// A worker the deck paired with: its NodeId comes from TLS, never from a message (rule 8).
/// The contact names that NodeId: the deck refuses one that names another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedWorker {
    /// The worker's address, from `PairRequest`: its node is the handshake's NodeId.
    pub contact: Contact,
    /// Its display name, cleaned (specs/01-pairing.md, Data).
    pub name: String,
}

impl PairedWorker {
    /// The worker's NodeId: the node of its contact.
    pub fn id(&self) -> NodeId {
        self.contact.node()
    }
}

/// The deck's pairing state: its one invite, its name, and how a paired worker is saved.
///
/// `save` writes the worker list and returns an error code on failure; `on_paired` hears
/// each pairing after its save.
#[expect(
    clippy::disallowed_types,
    reason = "TBD: removed by M2.15 step 3 (architecture.md, Lock exceptions)"
)]
pub struct PairingServer<S, P> {
    invite: Mutex<Option<PendingInvite>>,
    deck_name: String,
    save: S,
    on_paired: P,
}

impl<S, P> std::fmt::Debug for PairingServer<S, P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingServer")
            .field("deck_name", &self.deck_name)
            .finish_non_exhaustive()
    }
}

impl<S, P> PairingServer<S, P>
where
    S: Fn(&PairedWorker) -> Result<(), String>,
    P: Fn(&PairedWorker),
{
    /// A server with no invite: it refuses every connection until one is `Waiting`.
    #[expect(
        clippy::disallowed_types,
        reason = "TBD: removed by M2.15 step 3 (architecture.md, Lock exceptions)"
    )]
    pub fn new(deck_name: String, save: S, on_paired: P) -> Self {
        Self {
            invite: Mutex::new(None),
            deck_name,
            save,
            on_paired,
        }
    }

    /// Replaces the invite. The old secret stops working at once (rule 3).
    pub fn set_invite(&self, invite: PendingInvite) {
        *self.lock() = Some(invite);
    }

    /// Runs `f` on the invite, if there is one.
    pub fn with_invite<R>(&self, f: impl FnOnce(&mut PendingInvite) -> R) -> Option<R> {
        self.lock().as_mut().map(f)
    }

    fn lock(&self) -> MutexGuard<'_, Option<PendingInvite>> {
        self.invite.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn waiting(&self) -> bool {
        self.lock().as_ref().is_some_and(PendingInvite::waiting)
    }

    /// Rule 9: the atomic claim, then the save before `PairOk`. `Err` is a log code.
    fn admit(
        &self,
        peer: NodeId,
        secret: &PairSecret,
        name: &str,
        contact: Contact,
    ) -> Result<PairedWorker, &'static str> {
        // Rule 8: the contact names the TLS NodeId; checked before the secret is spent.
        if contact.node() != peer {
            return Err("pair.contact_mismatch");
        }
        let mut slot = self.lock();
        let invite = slot.as_mut().ok_or("pair.not_waiting")?;
        invite.claim(secret).map_err(|d| d.code())?;
        let worker = PairedWorker {
            contact,
            name: one_line_name(name),
        };
        if let Err(code) = (self.save)(&worker) {
            tracing::warn!(code, "paired worker not saved");
            invite.save_failed(&code);
            return Err("pair.save_failed");
        }
        invite.paired(&worker.name);
        Ok(worker)
    }
}

/// Serves pairing connections on `transport` until it closes; returns why it stopped.
///
/// Each accepted connection, from any NodeId, is served only while the invite is
/// `Waiting` and fewer than [`MAX_PAIRING_CONNS`] are in flight; otherwise it is closed as
/// refused at once (rule 4). A served connection must deliver `PairRequest` before its
/// `timeout()` (`PAIR_TIMEOUT`) fires.
pub async fn serve_pairings<T, S, P, F>(
    transport: &T,
    server: &PairingServer<S, P>,
    timeout: impl Fn() -> F,
) -> TransportError
where
    T: Transport,
    S: Fn(&PairedWorker) -> Result<(), String>,
    P: Fn(&PairedWorker),
    F: Future<Output = ()>,
{
    let mut active: Vec<Pin<Box<dyn Future<Output = ()> + '_>>> = Vec::new();
    let mut accept = Box::pin(transport.accept());
    poll_fn(|cx| {
        loop {
            match accept.as_mut().poll(cx) {
                Poll::Ready(Ok((peer, conn))) => {
                    accept.set(transport.accept());
                    if server.waiting() && active.len() < MAX_PAIRING_CONNS {
                        active.push(Box::pin(serve_one(conn, peer, server, timeout())));
                    } else {
                        tracing::debug!(%peer, "pairing connection refused: no room or no invite");
                        conn.close(CloseReason::Refused);
                    }
                }
                Poll::Ready(Err(e)) => return Poll::Ready(e),
                Poll::Pending => break,
            }
        }
        active.retain_mut(|f| f.as_mut().poll(cx).is_pending());
        Poll::Pending
    })
    .await
}

/// One pairing connection: `PairRequest` within `deadline`, then `PairOk` or a refusal.
async fn serve_one<C, S, P>(
    conn: C,
    peer: NodeId,
    server: &PairingServer<S, P>,
    deadline: impl Future<Output = ()>,
) where
    C: Conn,
    S: Fn(&PairedWorker) -> Result<(), String>,
    P: Fn(&PairedWorker),
{
    let outcome = match within(read_request(&conn), deadline).await {
        Some(Ok((secret, name, contact, send))) => server
            .admit(peer, &secret, &name, contact)
            .map(|worker| (worker, send)),
        Some(Err(code)) => Err(code),
        None => Err("pair.timeout"),
    };
    let (worker, mut send) = match outcome {
        Ok(admitted) => admitted,
        Err(code) => {
            tracing::info!(%peer, code, "pairing refused");
            conn.close(CloseReason::Refused);
            return;
        }
    };
    tracing::info!(worker = %worker.id(), name = %worker.name, "worker paired");
    (server.on_paired)(&worker);
    let ok = Message::PairOk {
        name: server.deck_name.clone(),
    };
    let mut wire = Vec::new();
    if encode(&ok, &mut wire).is_ok() && send.write_all(&wire).await.is_ok() {
        // The worker closes once it read `PairOk`. A stream that cannot finish is gone.
        drop(send.finish());
    }
    // Rule 9: never close a successful pairing connection; the worker closes it.
}

/// The first and only frame: `PairRequest`. Anything else is a log code.
async fn read_request<C: Conn>(
    conn: &C,
) -> Result<(PairSecret, String, Contact, C::Send), &'static str> {
    let (send, mut recv) = conn.accept_bi().await.map_err(|e| e.code())?;
    let mut dec = FrameDecoder::with_max(PAIR_FRAME_MAX);
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        match dec.next() {
            Ok(Some(Decoded::Message(Message::PairRequest {
                secret,
                name,
                contact,
            }))) => return Ok((secret, name, contact, send)),
            Ok(Some(_)) => return Err("pair.unexpected_message"),
            Ok(None) => {}
            Err(e) => return Err(e.code()),
        }
        let n = recv
            .read(&mut buf)
            .await
            .map_err(|e| e.code())?
            .ok_or("pair.no_request")?;
        dec.push(buf.get(..n).unwrap_or_default());
    }
}

/// `work`, or `None` once `deadline` fires first. Executor-agnostic.
async fn within<T>(work: impl Future<Output = T>, deadline: impl Future<Output = ()>) -> Option<T> {
    let mut work = pin!(work);
    let mut deadline = pin!(deadline);
    poll_fn(|cx| {
        if let Poll::Ready(v) = work.as_mut().poll(cx) {
            return Poll::Ready(Some(v));
        }
        deadline.as_mut().poll(cx).map(|()| None)
    })
    .await
}

#[cfg(test)]
mod tests;
