//! The pair request: its mac, and the deck's round trip (specs/core/01-connectivity.md, rules 7–10).

use lattice_key::NodeId;
use lattice_sync_proto::{
    Decoded, FrameDecoder, Message, PAIR_FRAME_MAX, PairId, PairKey, PairMac, encode, one_line_name,
};
use lattice_transport::{Conn, RecvStream, SendStream, TransportError};

use crate::identity::{Identity, mac};

/// Bytes read from the pairing stream per call.
const READ_CHUNK: usize = 4 * 1024;

/// The bytes a pair request signs: `pair_id`, `deck_id`, then the length-prefixed `name`.
fn request_body(pair_id: PairId, deck_id: NodeId, name: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(56usize.saturating_add(name.len()));
    body.extend_from_slice(pair_id.as_bytes());
    body.extend_from_slice(deck_id.as_bytes());
    let len = u32::try_from(name.len()).unwrap_or(u32::MAX);
    body.extend_from_slice(&len.to_be_bytes());
    body.extend_from_slice(name.as_bytes());
    body
}

/// The mac of a `PairRequest`: a keyed hash under `key` over `pair_id`, `deck_id` and `name`.
pub fn pair_mac(key: &PairKey, pair_id: PairId, deck_id: NodeId, name: &str) -> PairMac {
    mac(key, &request_body(pair_id, deck_id, name))
}

/// True when `mac` is `key`'s mac of the three fields. Compares in constant time.
pub fn verify_pair(
    key: &PairKey,
    pair_id: PairId,
    deck_id: NodeId,
    name: &str,
    mac: &PairMac,
) -> bool {
    mac.matches(&pair_mac(key, pair_id, deck_id, name))
}

/// A pairing failed on the deck's side. Never holds the pair-key or peer bytes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PairError {
    /// The worker refused: wrong mac, used, expired, replaced, or no pairing open.
    #[error("worker refused")]
    Denied,
    /// Dial or stream failure other than a refusal.
    #[error("transport: {}", .0.code())]
    Transport(TransportError),
    /// The worker sent bytes that are not a pairing reply; the code says how.
    #[error("protocol: {0}")]
    Protocol(&'static str),
    /// `identity` is not a pair identity.
    #[error("not a pair identity")]
    NotPair,
}

impl PairError {
    /// Stable code for logs and the UI.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Denied => "pair.denied",
            Self::Transport(e) => e.code(),
            Self::Protocol(code) => code,
            Self::NotPair => "pair.invalid_code",
        }
    }
}

impl From<TransportError> for PairError {
    fn from(e: TransportError) -> Self {
        match e {
            // The worker ends a refused pairing with a close (rule 10).
            TransportError::Refused | TransportError::Closed => Self::Denied,
            other => Self::Transport(other),
        }
    }
}

/// The deck's one round trip on `conn`, a connection to the worker: `PairRequest` out,
/// `PairOk` in. Returns the worker's cleaned display name. `deck` is the deck's NodeId, sent
/// as `deck_id`; `name` is the deck's display name.
///
/// The caller bounds it with `PAIR_TIMEOUT` and saves the worker on `Ok`.
///
/// # Errors
///
/// [`PairError`]: `pair.denied` when the worker closed the connection.
pub async fn request_pair<C: Conn>(
    conn: &C,
    identity: &Identity,
    deck: NodeId,
    name: &str,
) -> Result<String, PairError> {
    let Identity::Pair { pair_id, pair_key } = identity else {
        return Err(PairError::NotPair);
    };
    let request = Message::PairRequest {
        pair_id: *pair_id,
        deck_id: deck,
        name: name.to_owned(),
        mac: pair_mac(pair_key, *pair_id, deck, name),
    };
    let (mut send, mut recv) = conn.open_bi().await?;
    let mut wire = Vec::new();
    encode(&request, &mut wire).map_err(|e| PairError::Protocol(e.code()))?;
    send.write_all(&wire).await?;
    send.finish()?;
    match read_reply(&mut recv).await? {
        Message::PairOk { name } => Ok(one_line_name(&name)),
        _ => Err(PairError::Protocol("pair.unexpected_message")),
    }
}

/// The worker's one reply frame, at most `PAIR_FRAME_MAX` bytes.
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
            // The worker ended its stream without `PairOk`: a refusal.
            None => return Err(PairError::Denied),
        }
    }
}
