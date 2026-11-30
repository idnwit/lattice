//! The deck side of pairing (specs/01-pairing.md, rules 3a, 4 and 8–10; D53).
//!
//! [`PairingServer`] holds the deck's one [`PendingInvite`]. [`serve_pairings`] owns the
//! server and serves its transport: while the invite is `Waiting` it reads one
//! `PairRequest` per connection, at most [`MAX_PAIRING_CONNS`] at once. A valid secret
//! saves the worker, marks the invite `Paired`, and answers `PairOk`; the deck never closes
//! that connection. Anything else is closed as refused at once. Other tasks reach the
//! invite only through [`Invites`] (architecture.md › Ownership: no locks).
//!
//! No timers here: the caller passes a `PAIR_TIMEOUT` sleep for each connection, so the
//! crate runs on any executor.

use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::task::{Context, Poll};

use lattice_key::NodeId;
use lattice_sync_proto::{
    Contact, Decoded, FrameDecoder, Message, PAIR_FRAME_MAX, PairSecret, encode, one_line_name,
};
use lattice_transport::{CloseReason, Conn, RecvStream, SendStream, Transport, TransportError};
use tokio::sync::mpsc;

use crate::invite::PendingInvite;

mod invites;

use invites::Command;
pub use invites::{INVITE_COMMANDS, InviteChange, Invites, PairingGone};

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
/// each pairing after its save. [`serve_pairings`] takes it by value: it is the owner.
pub struct PairingServer<S, P> {
    invite: Option<PendingInvite>,
    /// Commands from [`Invites`]; `None` once every handle dropped.
    commands: Option<mpsc::Receiver<Command>>,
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

/// A pairing connection's future, boxed to sit in a list.
type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// A connection whose `PairRequest` was read, or failed to be: a log code.
struct Request<C: Conn> {
    conn: C,
    peer: NodeId,
    read: Result<(PairSecret, String, Contact, C::Send), &'static str>,
}

impl<S, P> PairingServer<S, P>
where
    S: Fn(&PairedWorker) -> Result<(), String>,
    P: Fn(&PairedWorker),
{
    /// A server with no invite, and the handle that reaches its invite while it serves. It
    /// refuses every connection until an invite is `Waiting`.
    pub fn new(deck_name: String, save: S, on_paired: P) -> (Self, Invites) {
        let (tx, rx) = mpsc::channel(INVITE_COMMANDS);
        let server = Self {
            invite: None,
            commands: Some(rx),
            deck_name,
            save,
            on_paired,
        };
        (server, Invites::new(tx))
    }

    /// Replaces the invite before serving. The old secret stops working at once (rule 3).
    pub fn set_invite(&mut self, invite: PendingInvite) {
        self.invite = Some(invite);
    }

    fn waiting(&self) -> bool {
        self.invite.as_ref().is_some_and(PendingInvite::waiting)
    }

    /// Runs every queued command, in order; registers `cx` for the next one.
    fn poll_commands(&mut self, cx: &mut Context<'_>) {
        while let Some(rx) = self.commands.as_mut() {
            match rx.poll_recv(cx) {
                Poll::Ready(Some(command)) => command.apply(&mut self.invite),
                Poll::Ready(None) => self.commands = None,
                Poll::Pending => break,
            }
        }
    }

    /// Rule 9: the claim, then the save before `PairOk`. `Err` is a log code. Only the
    /// owner calls it, so the first valid request wins (Invariant 3).
    fn admit(
        &mut self,
        peer: NodeId,
        secret: &PairSecret,
        name: &str,
        contact: Contact,
    ) -> Result<PairedWorker, &'static str> {
        // Rule 8: the contact names the TLS NodeId; checked before the secret is spent.
        if contact.node() != peer {
            return Err("pair.contact_mismatch");
        }
        let invite = self.invite.as_mut().ok_or("pair.not_waiting")?;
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

    /// Admits or refuses a read request; `Some` is the answer still to send.
    fn answer<C: Conn>(
        &mut self,
        request: Request<C>,
    ) -> Option<impl Future<Output = ()> + use<C, S, P>> {
        let Request { conn, peer, read } = request;
        let outcome = read.and_then(|(secret, name, contact, send)| {
            self.admit(peer, &secret, &name, contact)
                .map(|worker| (worker, send))
        });
        let (worker, send) = match outcome {
            Ok(admitted) => admitted,
            Err(code) => {
                tracing::info!(%peer, code, "pairing refused");
                conn.close(CloseReason::Refused);
                return None;
            }
        };
        tracing::info!(worker = %worker.id(), name = %worker.name, "worker paired");
        (self.on_paired)(&worker);
        Some(pair_ok(conn, send, self.deck_name.clone()))
    }
}

/// Serves pairing connections on `transport` until it closes; returns why it stopped.
///
/// It owns `server`: queued [`Invites`] commands run between connection events, and once
/// it returns or is dropped every handle gets [`PairingGone`]. Each accepted connection,
/// from any NodeId, is served only while the invite is `Waiting` and fewer than
/// [`MAX_PAIRING_CONNS`] are in flight; otherwise it is closed as refused at once (rule 4).
/// A served connection must deliver `PairRequest` before its `timeout()` (`PAIR_TIMEOUT`)
/// fires. Its secret is checked against the invite current at that moment.
pub async fn serve_pairings<T, S, P, F>(
    transport: &T,
    mut server: PairingServer<S, P>,
    timeout: impl Fn() -> F,
) -> TransportError
where
    T: Transport,
    S: Fn(&PairedWorker) -> Result<(), String>,
    P: Fn(&PairedWorker),
    F: Future<Output = ()>,
{
    let mut reading: Vec<Boxed<'_, Request<T::Conn>>> = Vec::new();
    let mut answering: Vec<Boxed<'_, ()>> = Vec::new();
    let mut accept = Box::pin(transport.accept());
    poll_fn(|cx| {
        server.poll_commands(cx);
        loop {
            match accept.as_mut().poll(cx) {
                Poll::Ready(Ok((peer, conn))) => {
                    accept.set(transport.accept());
                    if server.waiting()
                        && reading.len().saturating_add(answering.len()) < MAX_PAIRING_CONNS
                    {
                        reading.push(Box::pin(read_one(conn, peer, timeout())));
                    } else {
                        tracing::debug!(%peer, "pairing connection refused: no room or no invite");
                        conn.close(CloseReason::Refused);
                    }
                }
                Poll::Ready(Err(e)) => return Poll::Ready(e),
                Poll::Pending => break,
            }
        }
        reading.retain_mut(|f| match f.as_mut().poll(cx) {
            Poll::Ready(request) => {
                answering.extend(server.answer(request).map(|a| Box::pin(a) as Boxed<'_, ()>));
                false
            }
            Poll::Pending => true,
        });
        answering.retain_mut(|f| f.as_mut().poll(cx).is_pending());
        Poll::Pending
    })
    .await
}

/// One pairing connection's `PairRequest`, within `deadline`.
async fn read_one<C: Conn>(
    conn: C,
    peer: NodeId,
    deadline: impl Future<Output = ()>,
) -> Request<C> {
    let read = match within(read_request(&conn), deadline).await {
        Some(read) => read,
        None => Err("pair.timeout"),
    };
    Request { conn, peer, read }
}

/// Sends `PairOk` on an admitted connection.
async fn pair_ok<C: Conn>(conn: C, mut send: C::Send, deck_name: String) {
    let ok = Message::PairOk { name: deck_name };
    let mut wire = Vec::new();
    if encode(&ok, &mut wire).is_ok() && send.write_all(&wire).await.is_ok() {
        // The worker closes once it read `PairOk`. A stream that cannot finish is gone.
        drop(send.finish());
    }
    // Rule 9: no explicit `close` here, which could drop the unsent `PairOk`. Dropping our
    // handle closes the connection with the generic code (12-node.md, rule 18), as before.
    drop(conn);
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
