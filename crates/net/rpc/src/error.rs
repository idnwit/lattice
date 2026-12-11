use lattice_reliable_contract::ReliableError;

/// RPC protocol, codec, and transport failures.
#[derive(Debug, thiserror::Error)]
pub enum RpcError {
    /// The reliable transport failed.
    #[error(transparent)]
    Reliable(#[from] ReliableError),
    /// A frame announced more than `MAX_FRAME_LEN` payload bytes.
    #[error("frame length {len} exceeds MAX_FRAME_LEN")]
    FrameOversize {
        /// Announced payload length in bytes.
        len: usize,
    },
    /// A send direction finished in the middle of a frame.
    #[error("stream finished mid-frame")]
    FrameTruncated,
    /// A reliable stream implementation returned a zero-length read.
    #[error("reliable stream returned a zero-length read")]
    ZeroLengthRead,
    /// Postcard encoding failed.
    #[error("postcard encode failed: {0}")]
    Encode(postcard::Error),
    /// Postcard decoding failed.
    #[error("postcard decode failed: {0}")]
    Decode(postcard::Error),
    /// Extra bytes followed one postcard value.
    #[error("postcard value has {remaining} trailing bytes")]
    TrailingBytes {
        /// Count of bytes after the first value.
        remaining: usize,
    },
    /// The first frame was absent or was not a valid stream header.
    #[error("malformed stream header")]
    MalformedHeader,
    /// A call stream had no request frame.
    #[error("missing request frame")]
    MissingRequest,
    /// A call stream closed before its response or metadata frame.
    #[error("missing response frame")]
    MissingResponse,
    /// A one-shot message sequence contained another frame.
    #[error("unexpected extra frame during {context}")]
    ExtraFrame {
        /// The message sequence that rejected the frame.
        context: &'static str,
    },
    /// The callee does not serve this method.
    #[error("unknown method `{0}`")]
    UnknownMethod(String),
    /// The channel id is not in the v1 registry or is unavailable in this build.
    #[error("unknown or unavailable channel id {0}")]
    UnknownChannel(u32),
    /// An operation was attempted in the wrong stream phase.
    #[error("invalid call state for {operation}")]
    InvalidState {
        /// The rejected operation.
        operation: &'static str,
    },
}

impl RpcError {
    /// Stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Reliable(error) => error.code(),
            Self::FrameOversize { .. } => "rpc.frame_oversize",
            Self::FrameTruncated => "rpc.frame_truncated",
            Self::ZeroLengthRead => "rpc.zero_length_read",
            Self::Encode(_) => "rpc.encode",
            Self::Decode(_) => "rpc.decode",
            Self::TrailingBytes { .. } => "rpc.trailing_bytes",
            Self::MalformedHeader => "rpc.malformed_header",
            Self::MissingRequest => "rpc.missing_request",
            Self::MissingResponse => "rpc.missing_response",
            Self::ExtraFrame { .. } => "rpc.extra_frame",
            Self::UnknownMethod(_) => "rpc.unknown_method",
            Self::UnknownChannel(_) => "rpc.unknown_channel",
            Self::InvalidState { .. } => "rpc.invalid_state",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_error_codes_are_exact() {
        let cases: [(RpcError, &str); 12] = [
            (RpcError::FrameOversize { len: 0 }, "rpc.frame_oversize"),
            (RpcError::FrameTruncated, "rpc.frame_truncated"),
            (RpcError::ZeroLengthRead, "rpc.zero_length_read"),
            (
                RpcError::TrailingBytes { remaining: 0 },
                "rpc.trailing_bytes",
            ),
            (RpcError::MalformedHeader, "rpc.malformed_header"),
            (RpcError::MissingRequest, "rpc.missing_request"),
            (RpcError::MissingResponse, "rpc.missing_response"),
            (RpcError::ExtraFrame { context: "x" }, "rpc.extra_frame"),
            (
                RpcError::UnknownMethod("x".to_owned()),
                "rpc.unknown_method",
            ),
            (RpcError::UnknownChannel(0), "rpc.unknown_channel"),
            (
                RpcError::InvalidState { operation: "x" },
                "rpc.invalid_state",
            ),
            (
                RpcError::Reliable(ReliableError::Closed),
                ReliableError::Closed.code(),
            ),
        ];
        for (error, want) in cases {
            assert_eq!(error.code(), want, "case={want}");
        }
        let encode = RpcError::Encode(postcard::Error::WontImplement);
        assert_eq!(encode.code(), "rpc.encode", "case=rpc.encode");
        let decode = RpcError::Decode(postcard::Error::WontImplement);
        assert_eq!(decode.code(), "rpc.decode", "case=rpc.decode");
    }
}
