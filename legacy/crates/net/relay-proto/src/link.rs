//! Link frames: the Noise_IK handshake framed as WireGuard's, and the session records
//! (16-link-handshake.md › Wire; D64). Peer control, `0x33`–`0x37`: raw on a direct path, the
//! payload of `SEND`/`RECV` on a relay path. The relay never reads them.
//!
//! Framing only. Every field past the type and the session indexes is opaque here: the
//! ephemeral key, the sealed parts, the `tag`, the macs and the cookie are made and checked
//! by `lattice-link` (keys and `tag`: `lattice-key`). Integers are big-endian (01-transport.md,
//! Relay wire format › Fields). Bytes after the fixed fields of a fixed-size frame are
//! ignored, as for every fixed-size relay message.

/// Bytes of an `INIT`.
pub const INIT_LEN: usize = 185;

/// Bytes of a `RESP`.
pub const RESP_LEN: usize = 89;

/// Bytes of a `COOKIE_REPLY`.
pub const COOKIE_REPLY_LEN: usize = 61;

/// Bytes of an `UNKNOWN_INDEX`.
pub const UNKNOWN_INDEX_LEN: usize = 5;

/// Bytes of the shortest `DATA`: type 1 + `receiver` 4 + `counter` 8 + the AEAD tag of an
/// empty record. A `DATA` with an `n`-byte record is `DATA_MIN_LEN + n` bytes.
pub const DATA_MIN_LEN: usize = 29;

/// Bytes the AEAD adds to what it seals (ChaCha20-Poly1305 and XChaCha20-Poly1305).
pub const AEAD_TAG_LEN: usize = 16;

/// The type bytes (01-transport.md, Relay wire format).
const INIT: u8 = 0x33;
const RESP: u8 = 0x34;
const DATA: u8 = 0x35;
const COOKIE_REPLY: u8 = 0x36;
const UNKNOWN_INDEX: u8 = 0x37;

/// A random 32-bit session index (`sender`, `receiver`; rule 8), kept as its 4 wire bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionIndex([u8; 4]);

impl SessionIndex {
    /// Wraps 4 index bytes, drawn at random or read from the wire.
    pub fn from_bytes(bytes: [u8; 4]) -> Self {
        Self(bytes)
    }

    /// The 4 wire bytes, as the `tag` hashes them (rule 11).
    pub fn to_bytes(self) -> [u8; 4] {
        self.0
    }
}

/// `INIT`, Noise_IK message 1: `[0x33][sender 4][ephemeral 32][static 48][payload 60][tag 8]
/// [mac1 16][mac2 16]`, 185 bytes (rules 7–11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkInit {
    sender: SessionIndex,
    ephemeral: [u8; 32],
    sealed_static: [u8; 48],
    sealed_payload: [u8; 60],
    tag: [u8; 8],
    mac1: [u8; 16],
    mac2: [u8; 16],
}

impl LinkInit {
    /// An `INIT` from its fields: the initiator's index, its ephemeral public key, its
    /// encrypted static key, the encrypted payload (NodeId, boot id, `INIT` counter), the
    /// `tag` and both macs.
    pub fn new(
        sender: SessionIndex,
        ephemeral: [u8; 32],
        sealed_static: [u8; 48],
        sealed_payload: [u8; 60],
        tag: [u8; 8],
        mac1: [u8; 16],
        mac2: [u8; 16],
    ) -> Self {
        Self {
            sender,
            ephemeral,
            sealed_static,
            sealed_payload,
            tag,
            mac1,
            mac2,
        }
    }

    /// The initiator's session index.
    pub fn sender(&self) -> SessionIndex {
        self.sender
    }

    /// The initiator's ephemeral X25519 public key.
    pub fn ephemeral(&self) -> &[u8; 32] {
        &self.ephemeral
    }

    /// The initiator's static X25519 public key, encrypted (rule 7).
    pub fn sealed_static(&self) -> &[u8; 48] {
        &self.sealed_static
    }

    /// The payload, encrypted: NodeId 32, boot id 8, `INIT` counter 4 (rule 7).
    pub fn sealed_payload(&self) -> &[u8; 60] {
        &self.sealed_payload
    }

    /// The `tag`, 8 opaque bytes (rule 11).
    pub fn tag(&self) -> &[u8; 8] {
        &self.tag
    }

    /// `mac1` (rule 9).
    pub fn mac1(&self) -> &[u8; 16] {
        &self.mac1
    }

    /// `mac2`; all zero without a cookie (rule 9).
    pub fn mac2(&self) -> &[u8; 16] {
        &self.mac2
    }

    fn read(bytes: &[u8]) -> Option<Self> {
        let (sender, rest) = bytes.split_first_chunk::<4>()?;
        let (ephemeral, rest) = rest.split_first_chunk::<32>()?;
        let (sealed_static, rest) = rest.split_first_chunk::<48>()?;
        let (sealed_payload, rest) = rest.split_first_chunk::<60>()?;
        let (tag, rest) = rest.split_first_chunk::<8>()?;
        let (mac1, rest) = rest.split_first_chunk::<16>()?;
        let (mac2, _) = rest.split_first_chunk::<16>()?;
        Some(Self::new(
            SessionIndex(*sender),
            *ephemeral,
            *sealed_static,
            *sealed_payload,
            *tag,
            *mac1,
            *mac2,
        ))
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.push(INIT);
        out.extend_from_slice(&self.sender.0);
        out.extend_from_slice(&self.ephemeral);
        out.extend_from_slice(&self.sealed_static);
        out.extend_from_slice(&self.sealed_payload);
        out.extend_from_slice(&self.tag);
        out.extend_from_slice(&self.mac1);
        out.extend_from_slice(&self.mac2);
    }
}

/// `RESP`, Noise_IK message 2: `[0x34][sender 4][receiver 4][ephemeral 32][empty 16]
/// [mac1 16][mac2 16]`, 89 bytes (rules 9, 19–20).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkResp {
    sender: SessionIndex,
    receiver: SessionIndex,
    ephemeral: [u8; 32],
    sealed_empty: [u8; 16],
    mac1: [u8; 16],
    mac2: [u8; 16],
}

impl LinkResp {
    /// A `RESP` from its fields: the responder's index, the initiator's index it answers,
    /// the responder's ephemeral key, the sealed empty payload and both macs.
    pub fn new(
        sender: SessionIndex,
        receiver: SessionIndex,
        ephemeral: [u8; 32],
        sealed_empty: [u8; 16],
        mac1: [u8; 16],
        mac2: [u8; 16],
    ) -> Self {
        Self {
            sender,
            receiver,
            ephemeral,
            sealed_empty,
            mac1,
            mac2,
        }
    }

    /// The responder's session index.
    pub fn sender(&self) -> SessionIndex {
        self.sender
    }

    /// The initiator's session index, from its `INIT`.
    pub fn receiver(&self) -> SessionIndex {
        self.receiver
    }

    /// The responder's ephemeral X25519 public key.
    pub fn ephemeral(&self) -> &[u8; 32] {
        &self.ephemeral
    }

    /// The empty payload, sealed: only its AEAD tag.
    pub fn sealed_empty(&self) -> &[u8; 16] {
        &self.sealed_empty
    }

    /// `mac1` (rule 9).
    pub fn mac1(&self) -> &[u8; 16] {
        &self.mac1
    }

    /// `mac2`; always zero from a conforming responder (rule 9).
    pub fn mac2(&self) -> &[u8; 16] {
        &self.mac2
    }

    fn read(bytes: &[u8]) -> Option<Self> {
        let (sender, rest) = bytes.split_first_chunk::<4>()?;
        let (receiver, rest) = rest.split_first_chunk::<4>()?;
        let (ephemeral, rest) = rest.split_first_chunk::<32>()?;
        let (sealed_empty, rest) = rest.split_first_chunk::<16>()?;
        let (mac1, rest) = rest.split_first_chunk::<16>()?;
        let (mac2, _) = rest.split_first_chunk::<16>()?;
        Some(Self::new(
            SessionIndex(*sender),
            SessionIndex(*receiver),
            *ephemeral,
            *sealed_empty,
            *mac1,
            *mac2,
        ))
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.push(RESP);
        out.extend_from_slice(&self.sender.0);
        out.extend_from_slice(&self.receiver.0);
        out.extend_from_slice(&self.ephemeral);
        out.extend_from_slice(&self.sealed_empty);
        out.extend_from_slice(&self.mac1);
        out.extend_from_slice(&self.mac2);
    }
}

/// `COOKIE_REPLY`: `[0x36][receiver 4][nonce 24][cookie 32]`, 61 bytes. The cookie is
/// sealed: 16 bytes and their AEAD tag (rule 10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkCookieReply {
    receiver: SessionIndex,
    nonce: [u8; 24],
    sealed_cookie: [u8; 32],
}

impl LinkCookieReply {
    /// A `COOKIE_REPLY` to the `INIT` of `receiver`.
    pub fn new(receiver: SessionIndex, nonce: [u8; 24], sealed_cookie: [u8; 32]) -> Self {
        Self {
            receiver,
            nonce,
            sealed_cookie,
        }
    }

    /// The `sender` of the `INIT` it answers.
    pub fn receiver(&self) -> SessionIndex {
        self.receiver
    }

    /// The random XChaCha20-Poly1305 nonce.
    pub fn nonce(&self) -> &[u8; 24] {
        &self.nonce
    }

    /// The sealed cookie.
    pub fn sealed_cookie(&self) -> &[u8; 32] {
        &self.sealed_cookie
    }

    fn read(bytes: &[u8]) -> Option<Self> {
        let (receiver, rest) = bytes.split_first_chunk::<4>()?;
        let (nonce, rest) = rest.split_first_chunk::<24>()?;
        let (sealed_cookie, _) = rest.split_first_chunk::<32>()?;
        Some(Self::new(SessionIndex(*receiver), *nonce, *sealed_cookie))
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.push(COOKIE_REPLY);
        out.extend_from_slice(&self.receiver.0);
        out.extend_from_slice(&self.nonce);
        out.extend_from_slice(&self.sealed_cookie);
    }
}

/// `DATA`: `[0x35][receiver 4][counter 8][record n + 16]`, `29 + n` bytes (rule 12). The
/// sealed record borrows from the datagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkData<'a> {
    receiver: SessionIndex,
    counter: u64,
    sealed: &'a [u8],
}

impl<'a> LinkData<'a> {
    /// A `DATA` record for the session `receiver`. `None` when `sealed` is shorter than an
    /// AEAD tag ([`AEAD_TAG_LEN`]).
    pub fn try_new(receiver: SessionIndex, counter: u64, sealed: &'a [u8]) -> Option<Self> {
        (sealed.len() >= AEAD_TAG_LEN).then_some(Self {
            receiver,
            counter,
            sealed,
        })
    }

    /// The receiver's session index.
    pub fn receiver(&self) -> SessionIndex {
        self.receiver
    }

    /// The record counter: the nonce and the replay window's position (rules 12, 21).
    pub fn counter(&self) -> u64 {
        self.counter
    }

    /// The sealed record: the inner message and its AEAD tag, at least [`AEAD_TAG_LEN`]
    /// bytes.
    pub fn sealed(&self) -> &'a [u8] {
        self.sealed
    }

    fn read(bytes: &'a [u8]) -> Option<Self> {
        let (receiver, rest) = bytes.split_first_chunk::<4>()?;
        let (counter, sealed) = rest.split_first_chunk::<8>()?;
        Self::try_new(
            SessionIndex(*receiver),
            u64::from_be_bytes(*counter),
            sealed,
        )
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.push(DATA);
        out.extend_from_slice(&self.receiver.0);
        out.extend_from_slice(&self.counter.to_be_bytes());
        out.extend_from_slice(self.sealed);
    }
}

/// One link frame (16-link-handshake.md › Wire).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkMsg<'a> {
    /// `INIT` (`0x33`).
    Init(LinkInit),
    /// `RESP` (`0x34`).
    Resp(LinkResp),
    /// `DATA` (`0x35`).
    Data(LinkData<'a>),
    /// `COOKIE_REPLY` (`0x36`).
    CookieReply(LinkCookieReply),
    /// `UNKNOWN_INDEX` (`0x37`): `[0x37][receiver 4]`, names the index a `DATA` had (rule 22).
    UnknownIndex(SessionIndex),
}

impl<'a> LinkMsg<'a> {
    /// Appends the wire form.
    pub fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Init(m) => m.write(out),
            Self::Resp(m) => m.write(out),
            Self::Data(m) => m.write(out),
            Self::CookieReply(m) => m.write(out),
            Self::UnknownIndex(receiver) => {
                out.push(UNKNOWN_INDEX);
                out.extend_from_slice(&receiver.0);
            }
        }
    }

    /// Decodes one frame; `None` for another type, fewer bytes than its fields, or a `DATA`
    /// shorter than [`DATA_MIN_LEN`]. Never panics.
    pub fn decode(bytes: &'a [u8]) -> Option<Self> {
        let (&kind, rest) = bytes.split_first()?;
        match kind {
            INIT => LinkInit::read(rest).map(Self::Init),
            RESP => LinkResp::read(rest).map(Self::Resp),
            DATA => LinkData::read(rest).map(Self::Data),
            COOKIE_REPLY => LinkCookieReply::read(rest).map(Self::CookieReply),
            UNKNOWN_INDEX => {
                let (receiver, _) = rest.split_first_chunk::<4>()?;
                Some(Self::UnknownIndex(SessionIndex(*receiver)))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
