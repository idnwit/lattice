//! Instance-id/journal-id conversion (ID-25 32-hex text, 16 raw bytes).

use lattice_proc_ipc::JournalId;

const IID_HEX_LEN: usize = 32;
const HEX_BYTES: usize = 16;

/// Parses the 32 lowercase hexadecimal characters of an instance id into the
/// raw 16-byte journal id (LP-15, ID-25).
pub fn journal_from_iid(iid: &str) -> Option<JournalId> {
    if iid.len() != IID_HEX_LEN {
        return None;
    }
    let mut bytes = [0_u8; HEX_BYTES];
    let (pairs, rest) = iid.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    for (slot, [high, low]) in bytes.iter_mut().zip(pairs.iter().copied()) {
        *slot = (hex_digit(high)? << 4) | hex_digit(low)?;
    }
    Some(JournalId::from_bytes(bytes))
}

/// Renders a journal id as the 32 lowercase hexadecimal instance id text.
pub fn iid_from_journal(journal: &JournalId) -> String {
    let mut out = String::with_capacity(IID_HEX_LEN);
    for byte in journal.as_bytes() {
        out.push(char::from(HEX_DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(HEX_DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

const HEX_DIGITS: [u8; 16] = *b"0123456789abcdef";

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iid_and_journal_roundtrip_byte_order() {
        let text = "0123456789abcdef0123456789abcdef";
        let journal = journal_from_iid(text).expect("valid iid");
        assert_eq!(journal.as_bytes()[0], 0x01);
        assert_eq!(journal.as_bytes()[15], 0xef);
        assert_eq!(iid_from_journal(&journal), text);
        assert!(journal_from_iid("0123456789ABCDEF0123456789abcdef").is_none());
        assert!(journal_from_iid("short").is_none());
        assert!(journal_from_iid(&"z".repeat(32)).is_none());
    }
}
