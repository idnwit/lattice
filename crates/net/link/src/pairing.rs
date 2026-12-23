//! The values of the one-time pairing invite (PAIR-61, PAIR-79 of
//! `docs/specs/core/07-pairing-invite.md`).

use std::fmt;

/// Longest name carried with a pairing secret, in UTF-8 bytes
/// (`MAX_PAIR_NAME_BYTES`).
pub const MAX_PAIR_NAME_BYTES: usize = 64;

/// Length of an invite secret.
pub const PAIRING_SECRET_BYTES: usize = 16;

/// The one-time secret of an invite. `Debug` never shows it.
///
/// The derived equality is not constant time: whoever checks a secret a peer
/// sent compares [`Self::as_bytes`] in constant time.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PairingSecret([u8; PAIRING_SECRET_BYTES]);

impl PairingSecret {
    /// Wraps the bytes of a secret.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; PAIRING_SECRET_BYTES]) -> Self {
        Self(bytes)
    }

    /// Parses the payload text form: 32 lowercase hexadecimal characters.
    #[must_use]
    pub fn from_hex(text: &str) -> Option<Self> {
        let mut bytes = [0; PAIRING_SECRET_BYTES];
        let digits = text.as_bytes();
        if digits.len() != 2 * PAIRING_SECRET_BYTES {
            return None;
        }
        let nibble = |digit: u8| match digit {
            b'0'..=b'9' => Some(digit - b'0'),
            b'a'..=b'f' => Some(digit - b'a' + 10),
            _ => None,
        };
        let (pairs, _) = digits.as_chunks::<2>();
        for (byte, &[high, low]) in bytes.iter_mut().zip(pairs) {
            *byte = (nibble(high)? << 4) | nibble(low)?;
        }
        Some(Self(bytes))
    }

    /// The payload text form. The caller keeps it out of logs and files.
    #[must_use]
    pub fn to_hex(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// The raw secret.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; PAIRING_SECRET_BYTES] {
        &self.0
    }
}

impl fmt::Debug for PairingSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairingSecret(redacted)")
    }
}

/// A node name sent with a secret: at most [`MAX_PAIR_NAME_BYTES`], no
/// control characters and no surrounding whitespace (PAIR-10, PAIR-79). It
/// may be empty.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PeerName {
    bytes: [u8; MAX_PAIR_NAME_BYTES],
    len: u8,
}

impl PeerName {
    /// No name.
    pub const EMPTY: Self = Self {
        bytes: [0; MAX_PAIR_NAME_BYTES],
        len: 0,
    };

    /// The name `text`, or `None` when it breaks a name rule.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let padded = text.chars().next().is_some_and(char::is_whitespace)
            || text.chars().next_back().is_some_and(char::is_whitespace);
        if padded || text.chars().any(char::is_control) {
            return None;
        }
        let mut bytes = [0; MAX_PAIR_NAME_BYTES];
        bytes
            .get_mut(..text.len())?
            .copy_from_slice(text.as_bytes());
        let len = u8::try_from(text.len()).ok()?;
        Some(Self { bytes, len })
    }

    /// The name text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        let bytes = self.bytes.get(..usize::from(self.len)).unwrap_or_default();
        // Construction copied a whole `str`, so this cannot fail.
        std::str::from_utf8(bytes).unwrap_or_default()
    }
}

impl fmt::Debug for PeerName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

/// What a node sends to prove an invite: the secret and its own name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairingProof {
    /// The invite secret.
    pub secret: PairingSecret,
    /// The sender's name.
    pub name: PeerName,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_round_trips_and_never_prints() {
        let secret = PairingSecret::from_bytes([0xab; 16]);
        let hex = "ab".repeat(16);
        assert_eq!(secret.to_hex(), hex, "case=hex");
        assert_eq!(PairingSecret::from_hex(&hex), Some(secret), "case=parse");
        for bad in [
            "",
            &hex[..30],
            &hex.to_uppercase(),
            &format!("{hex}a"),
            &"g".repeat(32),
        ] {
            assert_eq!(PairingSecret::from_hex(bad), None, "case={bad}");
        }
        assert!(!format!("{secret:?}").contains("ab"), "case=redacted");
    }

    #[test]
    fn a_name_follows_the_name_rules() {
        let long = "n".repeat(64);
        for good in ["", "work laptop", long.as_str(), "máy"] {
            assert_eq!(PeerName::new(good).map(|n| n.as_str() == good), Some(true));
        }
        for bad in [
            " a",
            "a ",
            "a\nb",
            "\u{7}",
            &"n".repeat(65),
            &"é".repeat(33),
        ] {
            assert_eq!(PeerName::new(bad), None, "case={bad:?}");
        }
    }
}
