//! Identifier encoding of ID-25: instance and project ids on the wire.

use std::fmt;

/// Length in bytes of the id wire encoding (ID-25): exactly 32 lowercase
/// hexadecimal characters naming 128 bits of worker-allocated opaque id.
pub const ID_LEN: usize = 32;

/// Whether `value` is a valid id encoding per ID-25: exactly [`ID_LEN`]
/// lowercase hexadecimal characters (`0-9a-f`). Any other string in an id
/// position is corruption per sync rules (ID-26).
pub fn is_valid_id_encoding(value: &str) -> bool {
    value.len() == ID_LEN
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A validated instance id in the encoding of ID-25.
///
/// Construction is checked; the value is immutable once built, so every
/// use site — stream names, map keys, placement references — carries a
/// valid encoding by construction.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstanceId(String);

impl InstanceId {
    /// Builds an instance id from its wire encoding, or `None` when the
    /// encoding is invalid per ID-25.
    pub fn new(encoding: &str) -> Option<Self> {
        is_valid_id_encoding(encoding).then(|| Self(encoding.to_owned()))
    }

    /// The wire encoding: 32 lowercase hexadecimal characters.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for InstanceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
