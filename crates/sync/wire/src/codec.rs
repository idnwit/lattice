use crate::error::SyncWireError;
use crate::message::SyncMessage;

/// Encodes one message as its canonical postcard bytes (SP-86).
///
/// Canonical means minimal varints and no padding; encoding into an
/// in-memory `Vec` is infallible for derived serde types, so encoding
/// cannot fail.
#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for derived serde types: no IO, no custom serializer errors"
)]
pub fn encode_message(message: &SyncMessage) -> Vec<u8> {
    postcard::to_allocvec(message).expect("serializing to a Vec is infallible")
}

/// Decodes canonical postcard bytes strictly (SP-86).
///
/// Strictness is decode-then-reencode equality: malformed bytes, unknown
/// variants, trailing bytes, and non-minimal varints all fail. Every
/// violation is incompatible-peer in the failure classes of
/// `docs/specs/core/04-sync-protocol.md`, never corruption.
///
/// # Errors
///
/// [`SyncWireError::Decode`] for any input that is not the canonical
/// encoding of a message.
pub fn decode_message(bytes: &[u8]) -> Result<SyncMessage, SyncWireError> {
    let message: SyncMessage = postcard::from_bytes(bytes).map_err(|_| SyncWireError::Decode)?;
    if encode_message(&message) != bytes {
        return Err(SyncWireError::Decode);
    }
    Ok(message)
}
