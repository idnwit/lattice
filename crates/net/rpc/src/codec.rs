use crate::error::RpcError;
use bytes::Bytes;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// Width of the big-endian frame length prefix in bytes (RPC-15).
pub const FRAME_LEN_BYTES: usize = 4;
/// Largest accepted frame payload in bytes: 1 MiB (RPC-15).
pub const MAX_FRAME_LEN: usize = 1_048_576;
/// Registry id of the sync channel (RPC-22).
pub const SYNC_CHANNEL_ID: u32 = 0;
/// Registry id of the test-only channel (RT-11).
pub const TEST_CHANNEL_ID: u32 = 1;
/// Registry id of the intent channel, opened by a deck (WH-103).
pub const INTENT_CHANNEL_ID: u32 = 2;

/// First frame on every stream, encoded with postcard (RPC-11 through RPC-14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamHeader {
    /// The stream is a call to `method`.
    Call {
        /// Namespaced method name owned by a method-registry spec.
        method: String,
    },
    /// The stream is one instance of a registered channel.
    Channel {
        /// Channel id from the RPC registry.
        channel_id: u32,
    },
}

/// Encodes one frame as a u32 big-endian length prefix plus payload.
///
/// The payload length itself is never larger than memory already held by the
/// caller. Payloads over `MAX_FRAME_LEN` are rejected before encoding.
pub fn encode_frame(payload: &[u8]) -> Result<Bytes, RpcError> {
    if payload.len() > MAX_FRAME_LEN {
        return Err(RpcError::FrameOversize { len: payload.len() });
    }
    let len =
        u32::try_from(payload.len()).map_err(|_| RpcError::FrameOversize { len: payload.len() })?;
    let mut out = Vec::with_capacity(FRAME_LEN_BYTES + payload.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(payload);
    Ok(Bytes::from(out))
}

/// Encodes one postcard value for use as a frame payload.
pub fn encode_postcard<T: Serialize>(value: &T) -> Result<Bytes, RpcError> {
    postcard::to_allocvec(value)
        .map(Bytes::from)
        .map_err(RpcError::Encode)
}

/// Decodes one postcard value and rejects trailing bytes.
pub fn decode_postcard<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, RpcError> {
    let (value, rest) = postcard::take_from_bytes(bytes).map_err(RpcError::Decode)?;
    if rest.is_empty() {
        Ok(value)
    } else {
        Err(RpcError::TrailingBytes {
            remaining: rest.len(),
        })
    }
}

/// Encodes a stream header as its complete postcard payload.
pub fn encode_header(header: &StreamHeader) -> Result<Bytes, RpcError> {
    encode_postcard(header)
}

/// Decodes a stream header payload strictly.
pub fn decode_header(bytes: &[u8]) -> Result<StreamHeader, RpcError> {
    decode_postcard(bytes).map_err(|_| RpcError::MalformedHeader)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_header_postcard_variant_order_is_exact() {
        let call = encode_header(&StreamHeader::Call {
            method: "a".to_owned(),
        })
        .expect("encode call header");
        assert_eq!(call.as_ref(), &[0, 1, b'a'], "case=call");
        let channel = encode_header(&StreamHeader::Channel { channel_id: 0 }).expect("encode");
        assert_eq!(channel.as_ref(), &[1, 0], "case=channel");
    }

    #[test]
    fn registry_channel_ids_are_exact() {
        assert_eq!(SYNC_CHANNEL_ID, 0, "case=sync");
        assert_eq!(TEST_CHANNEL_ID, 1, "case=test");
        assert_eq!(INTENT_CHANNEL_ID, 2, "case=intent");
    }

    #[test]
    fn decode_header_roundtrips_and_rejects_garbage() {
        for header in [
            StreamHeader::Call {
                method: "test.echo".to_owned(),
            },
            StreamHeader::Channel {
                channel_id: SYNC_CHANNEL_ID,
            },
        ] {
            let encoded = encode_header(&header).expect("encode");
            assert_eq!(
                decode_header(&encoded).expect("decode"),
                header,
                "case=roundtrip"
            );
        }
        assert!(
            matches!(decode_header(&[0xff]), Err(RpcError::MalformedHeader)),
            "case=garbage"
        );
    }

    #[test]
    fn max_len_and_empty_frames_encode_exactly() {
        let payload = vec![0_u8; MAX_FRAME_LEN];
        let frame = encode_frame(&payload).expect("max frame");
        assert_eq!(frame.len(), FRAME_LEN_BYTES + MAX_FRAME_LEN, "case=max");
        let empty = encode_frame(&[]).expect("empty frame");
        assert_eq!(empty.as_ref(), &[0, 0, 0, 0], "case=empty");
    }

    #[test]
    fn encode_frame_rejects_oversize_payloads() {
        let payload = vec![0_u8; MAX_FRAME_LEN + 1];
        let error = encode_frame(&payload).expect_err("oversize");
        assert!(
            matches!(error, RpcError::FrameOversize { .. }),
            "case=oversize"
        );
    }

    #[test]
    fn strict_postcard_rejects_trailing_bytes() {
        let error = decode_postcard::<u8>(&[1, 0]).expect_err("trailing");
        assert!(
            matches!(error, RpcError::TrailingBytes { remaining: 1 }),
            "case=trailing"
        );
    }
}
