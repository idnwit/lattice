use serde::{Deserialize, Serialize};

use crate::error::WasmRuntimeError;
use crate::validate::validate_guest_error;

/// Canonical postcard response payload of every app intent call (WH-14).
///
/// Variant order is normative byte-for-byte and append-only: `0 = ok`
/// carries no payload and `1 = error(string)` carries the guest-authored
/// error string.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IntentResult {
    /// The intent transaction reached a valid success outcome.
    Ok,
    /// The guest returned a declared error without observable mutation.
    Error(String),
}

/// Canonical postcard encoding of one [`IntentResult`].
///
/// The value is intentionally serialized as-is without validation, including
/// when an unchecked in-memory value carries an over-long error string.
/// [`decode_intent_result`] is the acceptance boundary at which canonicality
/// and the error-string bound are enforced.
#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for derived serde types: no IO, no custom serializer errors"
)]
pub fn encode_intent_result(result: &IntentResult) -> Vec<u8> {
    postcard::to_allocvec(result).expect("serializing to a Vec is infallible")
}

/// Decodes and validates one canonical [`IntentResult`] (WH-14).
///
/// Canonicality is enforced by re-encoding and comparing bytes. Trailing
/// bytes, non-minimal varints, unknown enum variants, malformed UTF-8, and
/// error strings over `MAX_ERROR_BYTES` reject the complete payload.
///
/// # Errors
///
/// [`WasmRuntimeError::Decode`] for malformed or non-canonical bytes, or
/// [`WasmRuntimeError::Bound`] for an oversized error string.
pub fn decode_intent_result(bytes: &[u8]) -> Result<IntentResult, WasmRuntimeError> {
    let result: IntentResult = postcard::from_bytes(bytes).map_err(|_| WasmRuntimeError::Decode)?;
    if encode_intent_result(&result) != bytes {
        return Err(WasmRuntimeError::Decode);
    }
    if let IntentResult::Error(error) = &result {
        validate_guest_error(error)?;
    }
    Ok(result)
}
