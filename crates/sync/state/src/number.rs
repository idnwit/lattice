use std::hash::{Hash, Hasher};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

use crate::error::SyncStateError;

/// Canonical f64 tree number: NaN-free, `-0.0` normalized to `+0.0` (SP-76..SP-78).
///
/// Equality is equality of the IEEE-754 bit pattern of the canonical form.
#[derive(Clone, Copy, Debug)]
pub struct Number(f64);

impl Number {
    /// Validates and canonicalizes `value`: rejects NaN, maps `-0.0` to `+0.0`.
    ///
    /// # Errors
    ///
    /// [`SyncStateError::Nan`] when `value` is NaN.
    pub fn try_new(value: f64) -> Result<Self, SyncStateError> {
        if value.is_nan() {
            return Err(SyncStateError::Nan);
        }
        Ok(Self(canonicalize(value)))
    }

    /// The canonical value; never NaN, never `-0.0`.
    pub fn get(self) -> f64 {
        self.0
    }
}

fn canonicalize(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

impl PartialEq for Number {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for Number {}

impl Hash for Number {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.to_bits().hash(state);
    }
}

impl Serialize for Number {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(self.0)
    }
}

impl<'de> Deserialize<'de> for Number {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = f64::deserialize(deserializer)?;
        Self::try_new(value).map_err(D::Error::custom)
    }
}
