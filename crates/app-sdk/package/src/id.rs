//! Package identifiers of PP-2 and PP-33.

use std::fmt;

use crate::error::PackageError;

/// Length of a package identifier in its text encoding (PP-33).
pub const PACKAGE_ID_LEN: usize = 64;

/// The blake3 hash of canonical package bytes (PP-2, PP-33).
///
/// Its text form is exactly [`PACKAGE_ID_LEN`] lowercase hexadecimal
/// characters. `Ord` is byte-wise, which equals the lexicographic order of
/// the text form, so PP-19 ties compare either.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct PackageId([u8; 32]);

impl PackageId {
    /// Hashes canonical package bytes into their identifier.
    pub fn of_bytes(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
    }

    /// Parses the text form of PKR-4: 64 lowercase hex characters.
    ///
    /// # Errors
    ///
    /// [`PackageError::InvalidPackageId`] for any other text.
    pub fn parse(text: &str) -> Result<Self, PackageError> {
        if text.len() != PACKAGE_ID_LEN {
            return Err(PackageError::InvalidPackageId);
        }
        let mut hash = [0_u8; 32];
        let (pairs, _) = text.as_bytes().as_chunks::<2>();
        for (byte, [high, low]) in hash.iter_mut().zip(pairs) {
            let (Some(high), Some(low)) = (hex_value(*high), hex_value(*low)) else {
                return Err(PackageError::InvalidPackageId);
            };
            *byte = (high << 4) | low;
        }
        Ok(Self(hash))
    }
}

impl fmt::Display for PackageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

fn hex_value(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    }
}
