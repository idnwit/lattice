//! Pairing contract (specs/core/01-connectivity.md, Pairing flow; D66): connect info and the pair
//! request.
//!
//! `lattice pair` on a worker prints [`ConnectInfo`]: the worker's [`Contact`], a [`PairId`]
//! and a random one-time [`PairKey`]. The deck connects and sends
//! `Message::PairRequest{pair_id, deck_id, name, mac}`, where `mac` ([`PairMac`]) is a keyed
//! hash under the pair-key. The worker answers `Message::PairOk`.

use std::fmt;
use std::time::Duration;

use lattice_key::NodeId;
use serde::{Deserialize, Serialize};

use crate::contact::Contact;

/// Bytes of a [`PairKey`] and a [`PairMac`].
pub const PAIR_KEY_LEN: usize = 32;

/// Bytes of a [`PairId`]: a UUID.
pub const PAIR_ID_LEN: usize = 16;

/// Longest connect info text, in bytes: the `Pair` reply limit (specs/core/00-system-model.md,
/// Messages). A contact with a 253-byte relay host fits (specs/core/01-connectivity.md, Invariant 1).
pub const CONNECT_INFO_MAX: usize = 1024;

/// How long the worker keeps a pairing open (specs/core/01-connectivity.md, rule 3). The connect info
/// carries no expiry: only the worker enforces it.
pub const PAIR_TTL: Duration = Duration::from_secs(300);

/// Bound on one pairing connection: the worker's wait for `PairRequest`, the deck's wait for
/// `PairOk` (specs/core/01-connectivity.md, rule 8; proposed).
pub const PAIR_TIMEOUT: Duration = Duration::from_secs(15);

/// Longest pairing stream frame body: 4 KiB (specs/core/01-connectivity.md, Limits; proposed). Use it
/// with [`crate::FrameDecoder::with_max`].
pub const PAIR_FRAME_MAX: usize = 4 * 1024;

/// RFC 4648 base32 alphabet, lower case.
const BASE32: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// Names an open pairing: 16 random bytes, shown as a UUID.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PairId([u8; PAIR_ID_LEN]);

impl PairId {
    /// Wraps id bytes from the OS RNG.
    pub fn new(bytes: [u8; PAIR_ID_LEN]) -> Self {
        Self(bytes)
    }

    /// The raw bytes.
    pub fn as_bytes(&self) -> &[u8; PAIR_ID_LEN] {
        &self.0
    }
}

impl fmt::Display for PairId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, b) in self.0.iter().enumerate() {
            if matches!(i, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for PairId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PairId({self})")
    }
}

/// The random one-time key of connect info: 32 bytes from the OS RNG, derived from nothing.
/// It is the one-time secret and keys the [`PairMac`]. `Debug` never shows it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairKey([u8; PAIR_KEY_LEN]);

impl PairKey {
    /// Wraps key bytes from the OS RNG.
    pub fn new(bytes: [u8; PAIR_KEY_LEN]) -> Self {
        Self(bytes)
    }

    /// The raw bytes, for keying a hash. Never log them.
    pub fn as_bytes(&self) -> &[u8; PAIR_KEY_LEN] {
        &self.0
    }

    /// Compares in constant time, so timing does not leak how many bytes match.
    pub fn matches(&self, other: &PairKey) -> bool {
        ct_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for PairKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairKey(<redacted>)")
    }
}

/// The keyed hash a `PairRequest` carries to prove the pair-key (15-link.md › Connection
/// layer, rule 3). `lattice-conn` makes and checks it.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairMac([u8; PAIR_KEY_LEN]);

impl PairMac {
    /// Wraps mac bytes.
    pub fn new(bytes: [u8; PAIR_KEY_LEN]) -> Self {
        Self(bytes)
    }

    /// Compares in constant time.
    pub fn matches(&self, other: &PairMac) -> bool {
        ct_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for PairMac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairMac(..)")
    }
}

fn ct_eq(a: &[u8; PAIR_KEY_LEN], b: &[u8; PAIR_KEY_LEN]) -> bool {
    a.iter()
        .zip(b.iter())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

/// A worker's one-time offer to pair (specs/core/01-connectivity.md, Connect info).
///
/// Field order is the postcard layout: contact, pair-id, pair-key. The contact names the
/// worker (D54). No prefix, no version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectInfo {
    contact: Contact,
    pair_id: PairId,
    pair_key: PairKey,
}

/// Connect info that does not decode: not canonical base32, too long, trailing bytes, or a
/// malformed payload (a non-canonical host included). `pair.invalid_code` all the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("malformed connect info")]
pub struct ConnectInfoError;

impl ConnectInfoError {
    /// Stable code for logs and the UI.
    pub fn code(&self) -> &'static str {
        "pair.invalid_code"
    }
}

impl ConnectInfo {
    /// Connect info for the worker at `contact`.
    pub fn new(contact: Contact, pair_id: PairId, pair_key: PairKey) -> Self {
        Self {
            contact,
            pair_id,
            pair_key,
        }
    }

    /// The worker to dial and pin: the node of the contact.
    pub fn worker(&self) -> NodeId {
        self.contact.node()
    }

    /// The worker's address.
    pub fn contact(&self) -> &Contact {
        &self.contact
    }

    /// Names the open pairing.
    pub fn pair_id(&self) -> PairId {
        self.pair_id
    }

    /// The one-time key. Never log it.
    pub fn pair_key(&self) -> &PairKey {
        &self.pair_key
    }

    /// Base32 of the postcard payload. Holds the pair-key: never log it.
    pub fn encode(&self) -> String {
        // Every field encodes: the contact was validated when it was built.
        let bytes = postcard::to_allocvec(self).unwrap_or_default();
        let mut out = String::with_capacity(bytes.len().saturating_mul(2));
        base32_encode(&bytes, &mut out);
        out
    }

    /// Parses text made by [`ConnectInfo::encode`]. Case and surrounding spaces are ignored.
    ///
    /// # Errors
    ///
    /// [`ConnectInfoError`] when the base32 or the payload is wrong.
    pub fn decode(code: &str) -> Result<Self, ConnectInfoError> {
        let code = code.trim();
        if code.len() > CONNECT_INFO_MAX {
            return Err(ConnectInfoError);
        }
        let bytes = base32_decode(code).ok_or(ConnectInfoError)?;
        let (info, rest) =
            postcard::take_from_bytes::<ConnectInfo>(&bytes).map_err(|_| ConnectInfoError)?;
        if !rest.is_empty() {
            return Err(ConnectInfoError);
        }
        Ok(info)
    }
}

/// RFC 4648 base32, lower case, no padding.
fn base32_encode(bytes: &[u8], out: &mut String) {
    let (mut acc, mut bits) = (0u32, 0u32);
    for &b in bytes {
        acc = acc.wrapping_shl(8) | u32::from(b);
        bits = bits.wrapping_add(8);
        while bits >= 5 {
            bits = bits.wrapping_sub(5);
            out.push(symbol(acc.wrapping_shr(bits)));
        }
    }
    if bits > 0 {
        out.push(symbol(acc.wrapping_shl(5u32.wrapping_sub(bits))));
    }
}

fn symbol(v: u32) -> char {
    // `v & 0x1f` is below 32: always in the table.
    let i = usize::try_from(v & 0x1f).unwrap_or_default();
    BASE32.get(i).map_or('a', |&c| char::from(c))
}

/// Longest peer-sent name kept, in characters (specs/core/01-connectivity.md, Data; proposed).
pub const NAME_MAX_CHARS: usize = 64;

/// Unicode format characters (general category Cf, Unicode 16): bidi overrides, zero-width
/// characters, tags. Inclusive ranges.
const FORMAT_CHARS: &[(char, char)] = &[
    ('\u{00ad}', '\u{00ad}'),
    ('\u{0600}', '\u{0605}'),
    ('\u{061c}', '\u{061c}'),
    ('\u{06dd}', '\u{06dd}'),
    ('\u{070f}', '\u{070f}'),
    ('\u{0890}', '\u{0891}'),
    ('\u{08e2}', '\u{08e2}'),
    ('\u{180e}', '\u{180e}'),
    ('\u{200b}', '\u{200f}'),
    ('\u{202a}', '\u{202e}'),
    ('\u{2060}', '\u{2064}'),
    ('\u{2066}', '\u{206f}'),
    ('\u{feff}', '\u{feff}'),
    ('\u{fff9}', '\u{fffb}'),
    ('\u{110bd}', '\u{110bd}'),
    ('\u{110cd}', '\u{110cd}'),
    ('\u{13430}', '\u{1343f}'),
    ('\u{1bca0}', '\u{1bca3}'),
    ('\u{1d173}', '\u{1d17a}'),
    ('\u{e0001}', '\u{e0001}'),
    ('\u{e0020}', '\u{e007f}'),
];

fn is_format(c: char) -> bool {
    FORMAT_CHARS.iter().any(|&(lo, hi)| (lo..=hi).contains(&c))
}

/// A name a peer sent, safe for a one-line record and a terminal (specs/core/01-connectivity.md, Data):
/// control characters become spaces, format characters go, then it is trimmed and cut to
/// [`NAME_MAX_CHARS`].
pub fn one_line_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|&c| !is_format(c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let capped: String = clean.trim().chars().take(NAME_MAX_CHARS).collect();
    capped.trim_end().to_owned()
}

/// Inverse of [`base32_encode`]. Canonical only: `None` on any other character, on a length
/// that leaves a partial symbol (1, 3 or 6 symbols mod 8), or on non-zero spare bits.
fn base32_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len());
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let lower = c.to_ascii_lowercase();
        let v = BASE32.iter().position(|&s| s == lower)?;
        acc = acc.wrapping_shl(5) | u32::try_from(v).ok()?;
        bits = bits.wrapping_add(5);
        if bits >= 8 {
            bits = bits.wrapping_sub(8);
            out.push(u8::try_from(acc.wrapping_shr(bits) & 0xff).ok()?);
        }
    }
    // `bits` is below 8 here. 5 or more spare bits: a whole symbol carries no byte.
    let spare = acc & 1u32.wrapping_shl(bits).wrapping_sub(1);
    (bits < 5 && spare == 0).then_some(out)
}

#[cfg(test)]
mod tests;
