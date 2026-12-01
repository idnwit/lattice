//! TLV fields: `u16 tag | u32 len | bytes`, big-endian (04-worker.md, Local IPC).
//!
//! [`Payload`] writes them, [`Fields`] reads them. Unknown tags are kept and skipped by
//! callers; the last copy of a tag wins in [`Fields::get`].

use crate::frame::{Frame, FrameError, put_frame, wire_len};

/// Bytes before a TLV value: `u16 tag | u32 len`.
const TLV_HEADER_LEN: usize = 6;

/// One TLV field borrowed from a frame payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tlv<'a> {
    tag: u16,
    value: &'a [u8],
}

/// Iterator over TLV fields. Yields an error once on a truncated field, then stops.
#[derive(Debug)]
pub(crate) struct TlvIter<'a> {
    rest: &'a [u8],
}

impl<'a> TlvIter<'a> {
    /// Iterates the TLV fields in `bytes` (a payload or a nested TLV value).
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }

    fn split(&self) -> Option<(Tlv<'a>, &'a [u8])> {
        let (tag, rest) = self.rest.split_first_chunk::<2>()?;
        let (len, rest) = rest.split_first_chunk::<4>()?;
        let len = usize::try_from(u32::from_be_bytes(*len)).ok()?;
        let (value, rest) = rest.split_at_checked(len)?;
        let tag = u16::from_be_bytes(*tag);
        Some((Tlv { tag, value }, rest))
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

/// Appends one TLV field.
fn put_tlv(out: &mut Vec<u8>, tag: u16, value: &[u8]) {
    out.reserve(TLV_HEADER_LEN.saturating_add(value.len()));
    out.extend_from_slice(&tag.to_be_bytes());
    out.extend_from_slice(&wire_len(value.len()).to_be_bytes());
    out.extend_from_slice(value);
}

/// Builds a TLV payload field by field, then frames it or nests it in another field.
#[derive(Debug, Default)]
pub struct Payload(Vec<u8>);

impl Payload {
    /// An empty payload.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a field with raw bytes.
    #[must_use]
    pub fn bytes(mut self, tag: u16, v: &[u8]) -> Self {
        put_tlv(&mut self.0, tag, v);
        self
    }

    /// Appends a `u16` field.
    #[must_use]
    pub fn u16(self, tag: u16, v: u16) -> Self {
        self.bytes(tag, &v.to_be_bytes())
    }

    /// Appends a `u64` field.
    #[must_use]
    pub fn u64(self, tag: u16, v: u64) -> Self {
        self.bytes(tag, &v.to_be_bytes())
    }

    /// The fields as bytes: the value of a nested TLV field.
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    /// Appends one frame of type `msg_type` with these fields to `out`.
    pub fn frame(self, msg_type: u16, out: &mut Vec<u8>) {
        put_frame(out, msg_type, &self.0);
    }
}

/// The fields of one payload, validated as a whole TLV sequence.
#[derive(Debug)]
pub struct Fields<'a>(Vec<(u16, &'a [u8])>);

impl<'a> Fields<'a> {
    /// Reads the fields of a nested TLV value.
    ///
    /// # Errors
    ///
    /// [`FrameError::Truncated`] when a field ends early.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, FrameError> {
        TlvIter::new(bytes)
            .map(|t| t.map(|t| (t.tag, t.value)))
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// Reads the fields of a frame's payload.
    ///
    /// # Errors
    ///
    /// [`FrameError::Truncated`] when a field ends early.
    pub fn of(frame: &'a Frame) -> Result<Self, FrameError> {
        frame
            .tlvs()
            .map(|t| t.map(|t| (t.tag, t.value)))
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// The last copy of `tag`, if any.
    pub fn get(&self, tag: u16) -> Option<&'a [u8]> {
        self.0
            .iter()
            .rev()
            .find(|(t, _)| *t == tag)
            .map(|(_, v)| *v)
    }

    /// Every copy of `tag`, in order.
    pub fn all(&self, tag: u16) -> impl Iterator<Item = &'a [u8]> + '_ {
        self.0
            .iter()
            .filter(move |(t, _)| *t == tag)
            .map(|(_, v)| *v)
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
    /// [`FrameError::MissingTag`] when it is absent, [`FrameError::BadValue`] on another size.
    pub fn fixed<const N: usize>(&self, tag: u16) -> Result<[u8; N], FrameError> {
        <[u8; N]>::try_from(self.req(tag)?).map_err(|_| FrameError::BadValue(tag))
    }

    /// A required `u16` field.
    ///
    /// # Errors
    ///
    /// As [`Fields::fixed`].
    pub fn u16(&self, tag: u16) -> Result<u16, FrameError> {
        self.fixed(tag).map(u16::from_be_bytes)
    }

    /// A required `u64` field.
    ///
    /// # Errors
    ///
    /// As [`Fields::fixed`].
    pub fn u64(&self, tag: u16) -> Result<u64, FrameError> {
        self.fixed(tag).map(u64::from_be_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tlv_iter_reports_truncated_field_once() {
        let got: Vec<_> = TlvIter::new(&[0, 1, 0]).collect();
        assert_eq!(got, vec![Err(FrameError::Truncated)]);
    }

    #[test]
    fn fields_read_what_a_payload_wrote() {
        let mut wire = Vec::new();
        let nested = Payload::new().u16(3, 7).into_bytes();
        Payload::new()
            .u64(1, 9)
            .bytes(2, b"a")
            .bytes(2, b"b")
            .bytes(4, &nested)
            .frame(0x8001, &mut wire);
        let mut dec = crate::FrameDecoder::new();
        dec.push(&wire);
        let frame = dec.next_frame().unwrap().unwrap();
        let f = Fields::of(&frame).unwrap();
        assert_eq!(frame.msg_type(), 0x8001);
        assert_eq!(f.u64(1), Ok(9));
        assert_eq!(f.get(2), Some(&b"b"[..]), "last copy wins");
        assert_eq!(f.all(2).collect::<Vec<_>>(), vec![&b"a"[..], &b"b"[..]]);
        assert_eq!(Fields::parse(f.req(4).unwrap()).unwrap().u16(3), Ok(7));
        assert_eq!(f.req(5), Err(FrameError::MissingTag(5)));
        assert_eq!(f.u16(1), Err(FrameError::BadValue(1)));
    }
}
