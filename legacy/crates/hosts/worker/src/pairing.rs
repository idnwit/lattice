//! The worker side of pairing (specs/core/01-connectivity.md, rules 1–10; D66).
//!
//! One owner task holds at most one open pairing: its pair-id, its one-time pair-key, its
//! expiry and the worker name for it. Everything else reaches it through a [`Pairing`]
//! handle, which queues commands on a bounded channel (architecture.md › Ownership: no
//! locks). [`serve_pairing`] runs one connection of an unknown NodeId: it reads one
//! `PairRequest`, claims the pairing, saves the deck, then answers `PairOk`. Any refusal is
//! a close and writes nothing.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use lattice_key::NodeId;
use lattice_sync_proto::{
    Decoded, FrameDecoder, Message, PAIR_FRAME_MAX, PAIR_TIMEOUT, PAIR_TTL, PairId, PairKey,
    PairMac, encode, one_line_name,
};
use lattice_transport::{CloseReason, Conn, RecvStream, SendStream};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, timeout};

/// Pairing connections served at once (specs/core/01-connectivity.md, rule 8; proposed).
pub const MAX_PAIRING_CONNS: usize = 8;

/// Commands queued for the owner. A full queue makes the asker wait.
const COMMANDS: usize = 16;

/// Bytes read from a pairing stream per call.
const READ_CHUNK: usize = 4 * 1024;

/// Saves a paired deck: its NodeId and cleaned name. In `latticed`, a request to the
/// worker-files owner, which merges it into `worker/decks`.
pub type SaveFn = Arc<
    dyn Fn(NodeId, String) -> Pin<Box<dyn Future<Output = std::io::Result<()>> + Send>>
        + Send
        + Sync,
>;

/// Why a claim was refused. Only a log code: the deck sees a close (rule 10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PairDeny {
    /// No pairing is open: none made, used, or expired.
    #[error("no pairing open")]
    NotOpen,
    /// The request names another pair-id than the open one (replaced, or a guess).
    #[error("another pairing")]
    WrongPairing,
    /// The mac does not verify under the pair-key. The pairing stays open.
    #[error("bad mac")]
    BadMac,
}

impl PairDeny {
    /// Stable code for logs.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotOpen => "pair.not_open",
            Self::WrongPairing => "pair.wrong_pairing",
            Self::BadMac => "pair.bad_mac",
        }
    }
}

enum Cmd {
    Open {
        id: PairId,
        key: PairKey,
        name: String,
        reply: oneshot::Sender<()>,
    },
    IsOpen(oneshot::Sender<bool>),
    /// A pairing connection starts: `true` when fewer than [`MAX_PAIRING_CONNS`] run.
    Begin(oneshot::Sender<bool>),
    /// A pairing connection ended.
    End,
    Claim {
        pair_id: PairId,
        deck_id: NodeId,
        name: String,
        mac: PairMac,
        reply: oneshot::Sender<Result<String, PairDeny>>,
    },
}

/// The one open pairing. Holds the pair-key: no `Debug`.
struct Open {
    id: PairId,
    key: PairKey,
    name: String,
    expires: Instant,
}

/// A handle to the pairing owner. Cheap to clone. Once the owner ended, every call fails at
/// once and none waits.
#[derive(Clone)]
pub struct Pairing {
    tx: mpsc::Sender<Cmd>,
    save: SaveFn,
}

impl fmt::Debug for Pairing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pairing").finish_non_exhaustive()
    }
}

impl Pairing {
    /// Starts the owner task, which ends when the last handle drops. `save` writes a paired
    /// deck. Needs a tokio runtime.
    pub fn spawn(save: SaveFn) -> Self {
        let (tx, rx) = mpsc::channel(COMMANDS);
        tokio::spawn(owner(rx));
        Self { tx, save }
    }

    /// Opens a pairing named `id`, keyed by `key`, for [`PAIR_TTL`]. It replaces the open one
    /// at once (rule 1). `name` is the worker name sent in `PairOk`.
    ///
    /// # Errors
    ///
    /// `Err(())` once the owner ended.
    #[allow(clippy::result_unit_err, reason = "the only failure is a gone owner")]
    pub async fn open(&self, id: PairId, key: PairKey, name: String) -> Result<(), ()> {
        self.ask(|reply| Cmd::Open {
            id,
            key,
            name,
            reply,
        })
        .await
        .ok_or(())
    }

    /// True while a pairing is open: made, not used, not expired. `false` once the owner
    /// ended.
    pub async fn is_open(&self) -> bool {
        self.ask(Cmd::IsOpen).await.unwrap_or(false)
    }

    /// Checks a request and spends the pairing: the first valid one wins (rule 9). Returns
    /// the worker name for `PairOk`.
    ///
    /// # Errors
    ///
    /// [`PairDeny`]; a bad mac leaves the pairing open (rule 10).
    pub async fn claim(
        &self,
        pair_id: PairId,
        deck_id: NodeId,
        name: &str,
        mac: &PairMac,
    ) -> Result<String, PairDeny> {
        let asked = self
            .ask(|reply| Cmd::Claim {
                pair_id,
                deck_id,
                name: name.to_owned(),
                mac: *mac,
                reply,
            })
            .await;
        asked.unwrap_or(Err(PairDeny::NotOpen))
    }

    /// Takes a slot for one pairing connection, `None` at [`MAX_PAIRING_CONNS`] (rule 8) or
    /// once the owner ended.
    pub async fn begin(&self) -> Option<ConnSlot> {
        let granted = self.ask(Cmd::Begin).await?;
        granted.then(|| ConnSlot(self.tx.clone()))
    }

    async fn ask<R>(&self, command: impl FnOnce(oneshot::Sender<R>) -> Cmd) -> Option<R> {
        let (reply, answer) = oneshot::channel();
        self.tx.send(command(reply)).await.ok()?;
        answer.await.ok()
    }
}

/// One of the [`MAX_PAIRING_CONNS`] slots; frees itself on drop.
#[derive(Debug)]
pub struct ConnSlot(mpsc::Sender<Cmd>);

impl Drop for ConnSlot {
    fn drop(&mut self) {
        // The owner counts: tell it, without waiting in `drop`. With no runtime left the
        // process is ending and the count does not matter.
        let tx = self.0.clone();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            drop(rt.spawn(async move { drop(tx.send(Cmd::End).await) }));
        }
    }
}

/// The owner: the only code that touches the open pairing.
async fn owner(mut rx: mpsc::Receiver<Cmd>) {
    let mut open: Option<Open> = None;
    let mut conns = 0usize;
    while let Some(cmd) = rx.recv().await {
        if open.as_ref().is_some_and(|o| Instant::now() >= o.expires) {
            open = None;
        }
        match cmd {
            Cmd::Open {
                id,
                key,
                name,
                reply,
            } => {
                open = Some(Open {
                    id,
                    key,
                    name,
                    expires: Instant::now() + PAIR_TTL,
                });
                answer(reply, ());
            }
            Cmd::IsOpen(reply) => answer(reply, open.is_some()),
            Cmd::Begin(reply) => {
                let room = conns < MAX_PAIRING_CONNS;
                if room {
                    conns = conns.saturating_add(1);
                }
                answer(reply, room);
            }
            Cmd::End => conns = conns.saturating_sub(1),
            Cmd::Claim {
                pair_id,
                deck_id,
                name,
                mac,
                reply,
            } => {
                let verdict = match open.as_ref() {
                    None => Err(PairDeny::NotOpen),
                    Some(o) if o.id != pair_id => Err(PairDeny::WrongPairing),
                    Some(o)
                        if !lattice_conn::verify_pair(&o.key, pair_id, deck_id, &name, &mac) =>
                    {
                        Err(PairDeny::BadMac)
                    }
                    Some(_) => Ok(()),
                };
                let spent = match verdict {
                    Ok(()) => open.take().map(|o| o.name).ok_or(PairDeny::NotOpen),
                    Err(d) => Err(d),
                };
                answer(reply, spent);
            }
        }
    }
}

/// Sends a reply; it fails only when the asker stopped waiting, and the command applied.
fn answer<T>(reply: oneshot::Sender<T>, value: T) {
    if reply.send(value).is_err() {
        tracing::debug!("pairing reply unread: its asker stopped waiting");
    }
}

/// Serves one pairing connection from `peer`, a NodeId that is not in the allowlist, while a
/// pairing is open (rules 7–10). It reads one `PairRequest` within [`PAIR_TIMEOUT`]. On a
/// valid one it saves the deck, then sends `PairOk`; on anything else it closes the
/// connection as refused and writes nothing.
pub async fn serve_pairing<C: Conn>(conn: C, peer: NodeId, pairing: &Pairing) {
    let Some(_slot) = pairing.begin().await else {
        tracing::debug!(%peer, "pairing connection refused: no room");
        conn.close(CloseReason::Refused);
        return;
    };
    let admitted = timeout(PAIR_TIMEOUT, admit(&conn, peer, pairing)).await;
    let (mut send, worker) = match admitted {
        Ok(Ok(ok)) => ok,
        Ok(Err(code)) => {
            tracing::info!(%peer, code, "pairing refused");
            conn.close(CloseReason::Refused);
            return;
        }
        Err(_) => {
            tracing::info!(%peer, code = "pair.timeout", "pairing refused");
            conn.close(CloseReason::Refused);
            return;
        }
    };
    let mut wire = Vec::new();
    if encode(&Message::PairOk { name: worker }, &mut wire).is_ok()
        && send.write_all(&wire).await.is_ok()
    {
        // A stream that cannot finish is gone.
        drop(send.finish());
    }
    // No `close` yet: it could drop the unsent `PairOk`. The deck closes after it read it;
    // a deck that does not is closed after a grace period.
    drop(timeout(PAIR_TIMEOUT, conn.accept_bi()).await);
    conn.close(CloseReason::Done);
}

/// The request, checked and claimed, and the deck saved. `Err` is a log code.
async fn admit<C: Conn>(
    conn: &C,
    peer: NodeId,
    pairing: &Pairing,
) -> Result<(C::Send, String), &'static str> {
    let (send, mut recv) = conn.accept_bi().await.map_err(|e| e.code())?;
    let (pair_id, deck_id, name, mac) = read_request(&mut recv).await?;
    // The deck id names where to save, and must be the NodeId TLS proved (rule 7).
    if deck_id != peer {
        return Err("pair.deck_mismatch");
    }
    let worker = pairing
        .claim(pair_id, deck_id, &name, &mac)
        .await
        .map_err(|d| d.code())?;
    // Rule 9: the save comes before `PairOk`.
    let saved = (pairing.save)(deck_id, one_line_name(&name)).await;
    if let Err(e) = saved {
        tracing::warn!(kind = %e.kind(), "paired deck not saved");
        return Err("pair.save_failed");
    }
    tracing::info!(deck = %deck_id, "deck added to the allowlist");
    Ok((send, worker))
}

/// The first and only frame: `PairRequest`. Anything else is a log code.
async fn read_request<R: RecvStream>(
    recv: &mut R,
) -> Result<(PairId, NodeId, String, PairMac), &'static str> {
    let mut dec = FrameDecoder::with_max(PAIR_FRAME_MAX);
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        match dec.next() {
            Ok(Some(Decoded::Message(Message::PairRequest {
                pair_id,
                deck_id,
                name,
                mac,
            }))) => return Ok((pair_id, deck_id, name, mac)),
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

#[cfg(test)]
mod tests;
