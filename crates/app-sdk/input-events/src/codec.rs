use crate::error::InputEventError;
use crate::types::InputEventRecord;
use crate::validate::{IE_MAX_EVENT_BYTES, validate_event};

/// Canonical postcard encoding of one input event.
///
/// The value is serialized as-is; use [`crate::validate_event`] or
/// [`decode_event`] for acceptance decisions.
#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for derived serde types: no IO, no custom serializer errors"
)]
pub fn encode_event(record: &InputEventRecord) -> Vec<u8> {
    postcard::to_allocvec(record).expect("serializing to a Vec is infallible")
}

/// Decodes and validates one canonical input event.
///
/// Canonicality is enforced by re-encoding and comparing bytes. Trailing
/// bytes, non-minimal varints, invalid payloads, and validation failures
/// reject the complete event.
///
/// # Errors
///
/// [`InputEventError::Decode`] for malformed or non-canonical bytes, or the
/// validation error for an invalid decoded event.
pub fn decode_event(bytes: &[u8]) -> Result<InputEventRecord, InputEventError> {
    if bytes.len() > IE_MAX_EVENT_BYTES {
        return Err(InputEventError::Bound {
            what: "event-bytes",
        });
    }
    let record: InputEventRecord =
        postcard::from_bytes(bytes).map_err(|_| InputEventError::Decode)?;
    if encode_event(&record) != bytes {
        return Err(InputEventError::Decode);
    }
    validate_event(&record)?;
    Ok(record)
}
