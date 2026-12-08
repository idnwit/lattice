pub(crate) const PROBE: u8 = 0x01;
pub(crate) const PROBE_REPLY: u8 = 0x02;
const PROBE_LEN: usize = 9;

pub(crate) fn probe_bytes(kind: u8, token: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(PROBE_LEN);
    out.push(kind);
    out.extend_from_slice(&token.to_be_bytes());
    out
}

pub(crate) fn parse_probe(bytes: &[u8]) -> Option<(u8, u64)> {
    let (kind, rest) = bytes.split_first()?;
    let token = rest.first_chunk::<8>()?;
    if bytes.len() != PROBE_LEN {
        return None;
    }
    Some((*kind, u64::from_be_bytes(*token)))
}
