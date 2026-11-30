//! The worker side of pairing (specs/01-pairing.md, rules 8–11; D53).
//!
//! `latticed` decodes the invite, waits for its own contact, and dials the deck. [`pair`]
//! then runs the one round trip on that connection: `PairRequest` out, `PairOk` in. On
//! `PairOk` it adds the deck to the allowlist and closes the connection with the generic
//! close. A refusal is a transport close: the worker writes nothing.

use lattice_key::NodeId;
use lattice_sync_proto::{
    Contact, Decoded, FrameDecoder, Invite, Message, PAIR_FRAME_MAX, encode, one_line_name,
};
use lattice_transport::{CloseReason, Conn, RecvStream, SendStream, TransportError};
use tokio::time::{Instant, timeout_at};

use crate::decks_file::DecksFile;

/// Bytes read from the pairing stream per call.
const READ_CHUNK: usize = 4 * 1024;

/// Pairing failed. Never holds the secret or peer bytes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PairError {
    /// The deck refused: wrong secret, used, expired, replaced, or no invite open (rule 10).
    #[error("deck refused")]
    Denied,
    /// No `PairOk` by the deadline (rule 10).
    #[error("timed out")]
    Timeout,
    /// Dial or stream failure other than a refusal.
    #[error("transport: {}", .0.code())]
    Transport(TransportError),
    /// The deck sent bytes that are not a pairing reply; the code says how.
    #[error("protocol: {0}")]
    Protocol(&'static str),
    /// The allowlist could not be written.
    #[error("allowlist: {0}")]
    Allowlist(String),
}

impl PairError {
    /// Stable code for logs and the CLI.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Denied => "pair.denied",
            Self::Timeout => "pair.timeout",
            Self::Transport(e) => e.code(),
            Self::Protocol(code) => code,
            Self::Allowlist(_) => "pair.allowlist",
        }
    }
}

impl From<TransportError> for PairError {
    fn from(e: TransportError) -> Self {
        match e {
            // The deck ends a refused pairing with a close (rule 10).
            TransportError::Refused | TransportError::Closed => Self::Denied,
            other => Self::Transport(other),
        }
    }
}

/// A deck the worker now serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedDeck {
    /// The deck's NodeId: the one the invite named and TLS pinned.
    pub id: NodeId,
    /// Its display name, from `PairOk`, cleaned (specs/01-pairing.md, Data).
    pub name: String,
}

/// What the worker tells the deck about itself in `PairRequest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerCard {
    /// Display name (`build-01`).
    pub name: String,
    /// Where the deck reaches `latticed` (specs/02-connectivity.md, rule 18).
    pub contact: Contact,
}

/// Runs the pairing round trip on `conn`, a connection to the invite's deck, until
/// `deadline` (specs/01-pairing.md, rules 8–11).
///
/// Sends `PairRequest{secret, name, contact}` as the first and only frame. On `PairOk` it
/// adds the deck to `decks`, then closes `conn` with the generic close. On any failure it
/// closes `conn` too, and the allowlist is untouched unless the deck answered `PairOk`.
///
/// # Errors
///
/// [`PairError`]: `pair.denied` when the deck refused (closed the connection),
/// `pair.timeout` past `deadline`, `pair.allowlist` when the write failed.
pub async fn pair<C: Conn>(
    conn: &C,
    invite: &Invite,
    me: &WorkerCard,
    decks: &DecksFile,
    deadline: Instant,
) -> Result<PairedDeck, PairError> {
    let outcome = timeout_at(deadline, exchange(conn, invite, me, decks))
        .await
        .unwrap_or(Err(PairError::Timeout));
    // Rule 11: the generic close once paired. A failed exchange ends the connection too.
    conn.close(CloseReason::Done);
    outcome
}

async fn exchange<C: Conn>(
    conn: &C,
    invite: &Invite,
    me: &WorkerCard,
    decks: &DecksFile,
) -> Result<PairedDeck, PairError> {
    let (mut send, mut recv) = conn.open_bi().await?;
    let request = Message::PairRequest {
        secret: invite.secret().clone(),
        name: me.name.clone(),
        contact: me.contact.clone(),
    };
    let mut wire = Vec::new();
    encode(&request, &mut wire).map_err(|e| PairError::Protocol(e.code()))?;
    send.write_all(&wire).await?;
    send.finish()?;
    let name = match read_reply(&mut recv).await? {
        Message::PairOk { name } => one_line_name(&name),
        _ => return Err(PairError::Protocol("pair.unexpected_message")),
    };
    let deck = PairedDeck {
        id: invite.deck(),
        name,
    };
    save(decks, &deck).await?;
    tracing::info!(deck = %deck.id, name = %deck.name, "deck added to the allowlist");
    Ok(deck)
}

/// The deck's one reply frame, at most `PAIR_FRAME_MAX` bytes.
async fn read_reply<R: RecvStream>(recv: &mut R) -> Result<Message, PairError> {
    let mut dec = FrameDecoder::with_max(PAIR_FRAME_MAX);
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        match dec.next() {
            Ok(Some(Decoded::Message(msg))) => return Ok(msg),
            Ok(Some(Decoded::Unsupported)) => {
                return Err(PairError::Protocol("pair.unexpected_message"));
            }
            Ok(None) => {}
            Err(e) => return Err(PairError::Protocol(e.code())),
        }
        match recv.read(&mut buf).await? {
            Some(n) => dec.push(buf.get(..n).unwrap_or_default()),
            // The deck ended its stream without `PairOk`: a refusal.
            None => return Err(PairError::Denied),
        }
    }
}

/// Adds `deck` to the allowlist file, off the async threads.
async fn save(decks: &DecksFile, deck: &PairedDeck) -> Result<(), PairError> {
    let (decks, id, name) = (decks.clone(), deck.id, deck.name.clone());
    tokio::task::spawn_blocking(move || decks.add(id, &name))
        .await
        .map_err(|_| PairError::Allowlist("join".to_owned()))?
        .map_err(|e| PairError::Allowlist(e.kind().to_string()))
}

#[cfg(test)]
mod tests;
