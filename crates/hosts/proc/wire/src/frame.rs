use std::fmt;

/// Bytes before the TLV payload: `u32 len | u16 type | u16 flags`.
pub(crate) const HEADER_LEN: usize = 8;

/// Largest payload a frame may declare: 1 MiB.
pub const MAX_FRAME_LEN: usize = 1_048_576;

/// One decoded frame: type, flags, and its raw TLV payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    msg_type: u16,
    flags: u16,
    payload: Vec<u8>,
}

impl Frame {
    /// The frame's type code. Unknown codes are kept, not rejected.
    pub fn msg_type(&self) -> u16 {
        self.msg_type
    }

    /// The frame's flags. Version 1 defines only zero; the message codec
    /// rejects nonzero flags.
    pub fn flags(&self) -> u16 {
        self.flags
    }

    /// The raw TLV payload bytes.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// Why a frame or TLV sequence failed to parse or encode. Never holds peer bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    /// A declared payload or field length exceeds the frame limit.
    TooLong,
    /// A header, TLV header, or TLV value ends early.
    Truncated,
    /// A required TLV tag is absent.
    MissingTag(u16),
    /// A TLV value has the wrong size or an invalid value.
    BadValue(u16),
    /// A TLV value declared as UTF-8 is not valid UTF-8.
    InvalidUtf8(u16),
    /// A message frame carries nonzero flags, which version 1 forbids.
    BadFlags,
}

impl FrameError {
    /// Stable code for logs and `Error{malformed}` replies.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TooLong => "proc.too_long",
            Self::Truncated => "proc.truncated",
            Self::MissingTag(_) => "proc.missing_tag",
            Self::BadValue(_) => "proc.bad_value",
            Self::InvalidUtf8(_) => "proc.bad_utf8",
            Self::BadFlags => "proc.bad_flags",
        }
    }
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingTag(tag) | Self::BadValue(tag) | Self::InvalidUtf8(tag) => {
                write!(f, "{} (tag {tag:#06x})", self.code())
            }
            Self::TooLong | Self::Truncated | Self::BadFlags => f.write_str(self.code()),
        }
    }
}

impl std::error::Error for FrameError {}

/// Appends one frame header and payload to `out`.
///
/// # Errors
///
/// [`FrameError::TooLong`] when `payload` is longer than [`MAX_FRAME_LEN`];
/// nothing is written then.
pub fn encode_frame(
    msg_type: u16,
    flags: u16,
    payload: &[u8],
    out: &mut Vec<u8>,
) -> Result<(), FrameError> {
    if payload.len() > MAX_FRAME_LEN {
        return Err(FrameError::TooLong);
    }
    let len = u32::try_from(payload.len()).map_err(|_| FrameError::TooLong)?;
    out.reserve(HEADER_LEN.saturating_add(payload.len()));
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&msg_type.to_be_bytes());
    out.extend_from_slice(&flags.to_be_bytes());
    out.extend_from_slice(payload);
    Ok(())
}

/// Splits a byte stream into frames. Sans-IO: the caller feeds socket reads.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
}

impl FrameDecoder {
    /// An empty decoder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends bytes read from the socket.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Returns the next complete frame, or `Ok(None)` when more bytes are needed.
    ///
    /// # Errors
    ///
    /// [`FrameError::TooLong`] when the header declares a payload above
    /// [`MAX_FRAME_LEN`]. Framing is lost; the connection must close.
    pub fn next_frame(&mut self) -> Result<Option<Frame>, FrameError> {
        let Some((msg_type, flags, len)) = self.header()? else {
            return Ok(None);
        };
        let total = HEADER_LEN.saturating_add(len);
        if self.buf.len() < total {
            return Ok(None);
        }
        let payload = self
            .buf
            .get(HEADER_LEN..total)
            .ok_or(FrameError::Truncated)?
            .to_vec();
        self.buf.drain(..total);
        Ok(Some(Frame {
            msg_type,
            flags,
            payload,
        }))
    }

    fn header(&self) -> Result<Option<(u16, u16, usize)>, FrameError> {
        let Some((len_bytes, rest)) = self.buf.split_first_chunk::<4>() else {
            return Ok(None);
        };
        let Some((type_bytes, rest)) = rest.split_first_chunk::<2>() else {
            return Ok(None);
        };
        let Some((flags_bytes, _)) = rest.split_first_chunk::<2>() else {
            return Ok(None);
        };
        let len =
            usize::try_from(u32::from_be_bytes(*len_bytes)).map_err(|_| FrameError::TooLong)?;
        if len > MAX_FRAME_LEN {
            return Err(FrameError::TooLong);
        }
        Ok(Some((
            u16::from_be_bytes(*type_bytes),
            u16::from_be_bytes(*flags_bytes),
            len,
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_yields_none_until_a_frame_is_complete() {
        let mut dec = FrameDecoder::new();
        dec.push(&[0, 0, 0]);
        assert_eq!(dec.next_frame(), Ok(None));
        dec.push(&[2, 0, 4, 0, 0, 0xAA]);
        assert_eq!(dec.next_frame(), Ok(None));
        dec.push(&[0xBB]);
        let frame = dec.next_frame().unwrap().unwrap();
        assert_eq!(
            (frame.msg_type(), frame.flags(), frame.payload()),
            (4, 0, &[0xAA, 0xBB][..])
        );
        assert_eq!(dec.next_frame(), Ok(None));
    }

    #[test]
    fn decoder_rejects_a_frame_above_one_mib() {
        let mut dec = FrameDecoder::new();
        dec.push(&[0, 0x10, 0, 1, 0, 1, 0, 0]);
        assert_eq!(dec.next_frame(), Err(FrameError::TooLong));
    }

    #[test]
    fn decoder_accepts_the_exact_limit_and_rejects_one_more() {
        let payload = vec![7u8; MAX_FRAME_LEN];
        let mut wire = Vec::new();
        encode_frame(1, 0, &payload, &mut wire).unwrap();
        let mut dec = FrameDecoder::new();
        dec.push(&wire);
        let frame = dec.next_frame().unwrap().unwrap();
        assert_eq!(frame.payload().len(), MAX_FRAME_LEN);

        let over = MAX_FRAME_LEN.saturating_add(1);
        let len = u32::try_from(over).unwrap();
        let mut dec = FrameDecoder::new();
        dec.push(&len.to_be_bytes());
        dec.push(&[0, 1, 0, 0]);
        assert_eq!(dec.next_frame(), Err(FrameError::TooLong));
    }

    #[test]
    fn decoder_preserves_flags_and_splits_every_byte() {
        let mut wire = Vec::new();
        encode_frame(0x8001, 5, &[1, 2, 3], &mut wire).unwrap();
        encode_frame(0x8002, 0, &[], &mut wire).unwrap();
        let mut dec = FrameDecoder::new();
        let mut frames = Vec::new();
        for byte in &wire {
            dec.push(std::slice::from_ref(byte));
            while let Some(frame) = dec.next_frame().unwrap() {
                frames.push(frame);
            }
        }
        assert_eq!(frames.len(), 2);
        assert_eq!(
            (frames[0].msg_type(), frames[0].flags(), frames[0].payload()),
            (0x8001, 5, &[1, 2, 3][..])
        );
        assert_eq!(frames[1].payload(), &[][..]);
    }

    #[test]
    fn encode_frame_refuses_payloads_over_the_limit() {
        let payload = vec![0u8; MAX_FRAME_LEN.saturating_add(1)];
        let mut out = Vec::new();
        assert_eq!(
            encode_frame(1, 0, &payload, &mut out),
            Err(FrameError::TooLong)
        );
        assert!(out.is_empty());
    }

    #[test]
    fn frame_error_codes_are_stable() {
        assert_eq!(FrameError::TooLong.code(), "proc.too_long");
        assert_eq!(FrameError::Truncated.code(), "proc.truncated");
        assert_eq!(FrameError::MissingTag(1).code(), "proc.missing_tag");
        assert_eq!(FrameError::BadValue(1).code(), "proc.bad_value");
        assert_eq!(FrameError::InvalidUtf8(1).code(), "proc.bad_utf8");
        assert_eq!(FrameError::BadFlags.code(), "proc.bad_flags");
    }
}
