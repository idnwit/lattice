use crate::frame::{Frame, FrameError, encode_frame};

/// Bytes before a TLV value: `u16 tag | u32 len`.
pub(crate) const TLV_HEADER_LEN: usize = 6;

/// One TLV field borrowed from a frame payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tlv<'a> {
    tag: u16,
    value: &'a [u8],
}

/// Iterator over TLV fields. Yields an error once on a truncated field, then stops.
#[derive(Debug)]
struct TlvIter<'a> {
    rest: &'a [u8],
}

impl<'a> TlvIter<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }

    fn split(&self) -> Option<(Tlv<'a>, &'a [u8])> {
        let (tag, rest) = self.rest.split_first_chunk::<2>()?;
        let (len, rest) = rest.split_first_chunk::<4>()?;
        let len = usize::try_from(u32::from_be_bytes(*len)).ok()?;
        let (value, rest) = rest.split_at_checked(len)?;
        Some((
            Tlv {
                tag: u16::from_be_bytes(*tag),
                value,
            },
            rest,
        ))
    }
}

impl<'a> Iterator for TlvIter<'a> {
    type Item = Result<Tlv<'a>, FrameError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        match self.split() {
            Some((tlv, rest)) => {
                self.rest = rest;
                Some(Ok(tlv))
            }
            None => {
                self.rest = &[];
                Some(Err(FrameError::Truncated))
            }
        }
    }
}

fn field_len(len: usize) -> Result<u32, FrameError> {
    u32::try_from(len).map_err(|_| FrameError::TooLong)
}

/// Builds a TLV payload field by field, then frames it or nests it in another field.
///
/// A field whose byte length cannot fit the wire `u32` length records
/// [`FrameError::TooLong`]; the error surfaces from [`Payload::frame`] or
/// [`Payload::into_bytes`].
#[derive(Debug, Default, Clone)]
pub struct Payload {
    bytes: Vec<u8>,
    error: Option<FrameError>,
}

impl Payload {
    /// An empty payload.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a field with raw bytes.
    #[must_use]
    pub fn bytes(mut self, tag: u16, value: &[u8]) -> Self {
        if self.error.is_some() {
            return self;
        }
        match field_len(value.len()) {
            Ok(len) => {
                self.bytes
                    .reserve(TLV_HEADER_LEN.saturating_add(value.len()));
                self.bytes.extend_from_slice(&tag.to_be_bytes());
                self.bytes.extend_from_slice(&len.to_be_bytes());
                self.bytes.extend_from_slice(value);
            }
            Err(error) => self.error = Some(error),
        }
        self
    }

    /// Appends a big-endian `u16` field.
    #[must_use]
    pub fn u16(self, tag: u16, value: u16) -> Self {
        self.bytes(tag, &value.to_be_bytes())
    }

    /// Appends a big-endian `u32` field.
    #[must_use]
    pub fn u32(self, tag: u16, value: u32) -> Self {
        self.bytes(tag, &value.to_be_bytes())
    }

    /// Appends a big-endian `u64` field.
    #[must_use]
    pub fn u64(self, tag: u16, value: u64) -> Self {
        self.bytes(tag, &value.to_be_bytes())
    }

    /// Appends a big-endian `i32` field.
    #[must_use]
    pub fn i32(self, tag: u16, value: i32) -> Self {
        self.bytes(tag, &value.to_be_bytes())
    }

    /// The fields as bytes: the value of a nested TLV field.
    ///
    /// # Errors
    ///
    /// [`FrameError::TooLong`] when a field length cannot fit the wire `u32`.
    pub fn into_bytes(self) -> Result<Vec<u8>, FrameError> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(self.bytes),
        }
    }

    /// Appends one frame of type `msg_type` with flags `0` and these fields to `out`.
    ///
    /// # Errors
    ///
    /// [`FrameError::TooLong`] when a field length cannot fit the wire `u32`
    /// or the payload exceeds the frame limit.
    pub fn frame(self, msg_type: u16, out: &mut Vec<u8>) -> Result<(), FrameError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        encode_frame(msg_type, 0, &self.bytes, out)
    }
}

/// The fields of one payload, validated as a whole TLV sequence.
#[derive(Debug)]
pub struct Fields<'a>(Vec<(u16, &'a [u8])>);

impl<'a> Fields<'a> {
    /// Reads the fields of a payload or nested TLV value.
    ///
    /// # Errors
    ///
    /// [`FrameError::Truncated`] when a field ends early.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, FrameError> {
        TlvIter::new(bytes)
            .map(|tlv| tlv.map(|tlv| (tlv.tag, tlv.value)))
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// Reads the fields of a frame's payload.
    ///
    /// # Errors
    ///
    /// [`FrameError::Truncated`] when a field ends early.
    pub fn of(frame: &'a Frame) -> Result<Self, FrameError> {
        Self::parse(frame.payload())
    }

    /// The last copy of `tag`, if any.
    pub fn get(&self, tag: u16) -> Option<&'a [u8]> {
        self.0
            .iter()
            .rev()
            .find(|(candidate, _)| *candidate == tag)
            .map(|(_, value)| *value)
    }

    /// Every copy of `tag`, in wire order.
    pub fn all(&self, tag: u16) -> impl Iterator<Item = &'a [u8]> + '_ {
        self.0
            .iter()
            .filter(move |(candidate, _)| *candidate == tag)
            .map(|(_, value)| *value)
    }

    /// The last copy of a required `tag`.
    ///
    /// # Errors
    ///
    /// [`FrameError::MissingTag`] when it is absent.
    pub fn req(&self, tag: u16) -> Result<&'a [u8], FrameError> {
        self.get(tag).ok_or(FrameError::MissingTag(tag))
    }

    /// A required `tag` of exactly `N` bytes.
    ///
    /// # Errors
    ///
    /// [`FrameError::MissingTag`] when absent, [`FrameError::BadValue`] on
    /// another size.
    pub fn fixed<const N: usize>(&self, tag: u16) -> Result<[u8; N], FrameError> {
        <[u8; N]>::try_from(self.req(tag)?).map_err(|_| FrameError::BadValue(tag))
    }

    /// A required `u8` field.
    ///
    /// # Errors
    ///
    /// As [`Fields::fixed`].
    pub fn u8(&self, tag: u16) -> Result<u8, FrameError> {
        self.fixed::<1>(tag).map(|[value]| value)
    }

    /// A required big-endian `u16` field.
    ///
    /// # Errors
    ///
    /// As [`Fields::fixed`].
    pub fn u16(&self, tag: u16) -> Result<u16, FrameError> {
        self.fixed::<2>(tag).map(u16::from_be_bytes)
    }

    /// A required big-endian `u32` field.
    ///
    /// # Errors
    ///
    /// As [`Fields::fixed`].
    pub fn u32(&self, tag: u16) -> Result<u32, FrameError> {
        self.fixed::<4>(tag).map(u32::from_be_bytes)
    }

    /// A required big-endian `u64` field.
    ///
    /// # Errors
    ///
    /// As [`Fields::fixed`].
    pub fn u64(&self, tag: u16) -> Result<u64, FrameError> {
        self.fixed::<8>(tag).map(u64::from_be_bytes)
    }

    /// A required big-endian `i32` field.
    ///
    /// # Errors
    ///
    /// As [`Fields::fixed`].
    pub fn i32(&self, tag: u16) -> Result<i32, FrameError> {
        self.fixed::<4>(tag).map(i32::from_be_bytes)
    }

    /// A required UTF-8 field.
    ///
    /// # Errors
    ///
    /// [`FrameError::MissingTag`] when absent, [`FrameError::InvalidUtf8`]
    /// when the bytes are not UTF-8.
    pub fn str(&self, tag: u16) -> Result<&'a str, FrameError> {
        std::str::from_utf8(self.req(tag)?).map_err(|_| FrameError::InvalidUtf8(tag))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FrameDecoder;

    #[test]
    fn tlv_iter_reports_truncated_field_once() {
        let got: Vec<_> = TlvIter::new(&[0, 1, 0]).collect();
        assert_eq!(got, vec![Err(FrameError::Truncated)]);
    }

    #[test]
    fn fields_read_what_a_payload_wrote() {
        let mut wire = Vec::new();
        let nested = Payload::new().u16(3, 7).into_bytes().unwrap();
        Payload::new()
            .u64(1, 9)
            .bytes(2, b"a")
            .bytes(2, b"b")
            .bytes(4, &nested)
            .i32(5, -2)
            .u32(6, 0x0102_0304)
            .frame(0x8001, &mut wire)
            .unwrap();
        let mut dec = FrameDecoder::new();
        dec.push(&wire);
        let frame = dec.next_frame().unwrap().unwrap();
        let f = Fields::of(&frame).unwrap();
        assert_eq!(frame.msg_type(), 0x8001);
        assert_eq!(f.u64(1), Ok(9));
        assert_eq!(f.get(2), Some(&b"b"[..]), "last copy wins");
        assert_eq!(f.all(2).collect::<Vec<_>>(), vec![&b"a"[..], &b"b"[..]]);
        assert_eq!(Fields::parse(f.req(4).unwrap()).unwrap().u16(3), Ok(7));
        assert_eq!(f.req(0x99), Err(FrameError::MissingTag(0x99)));
        assert_eq!(f.u16(1), Err(FrameError::BadValue(1)));
        assert_eq!(f.i32(5), Ok(-2));
        assert_eq!(f.u32(6), Ok(0x0102_0304));
        assert_eq!(f.u8(7), Err(FrameError::MissingTag(7)));
    }

    #[test]
    fn utf8_fields_validate() {
        let mut wire = Vec::new();
        Payload::new()
            .bytes(1, b"ok")
            .bytes(2, &[0xFF])
            .frame(1, &mut wire)
            .unwrap();
        let mut dec = FrameDecoder::new();
        dec.push(&wire);
        let frame = dec.next_frame().unwrap().unwrap();
        let f = Fields::of(&frame).unwrap();
        assert_eq!(f.str(1), Ok("ok"));
        assert_eq!(f.str(2), Err(FrameError::InvalidUtf8(2)));
    }

    #[test]
    fn field_len_rejects_values_beyond_u32() {
        assert_eq!(field_len(0), Ok(0));
        assert_eq!(field_len(65_535), Ok(65_535));
        if usize::try_from(u32::MAX).is_ok_and(|max| max < usize::MAX) {
            assert_eq!(field_len(usize::MAX), Err(FrameError::TooLong));
            let payload = Payload {
                bytes: Vec::new(),
                error: Some(FrameError::TooLong),
            };
            assert_eq!(payload.into_bytes(), Err(FrameError::TooLong));
        }
    }

    #[test]
    fn truncated_tlv_fails_parse() {
        assert_eq!(
            Fields::parse(&[0, 1, 0, 0]).unwrap_err(),
            FrameError::Truncated
        );
        assert_eq!(
            Fields::parse(&[0, 1, 0, 0, 0, 4, 1]).unwrap_err(),
            FrameError::Truncated
        );
    }
}
