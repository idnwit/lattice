//! `OSC 52` clipboard writes held in runner memory (TV-33 to TV-35).

use crate::bounds::MAX_CLIPBOARD_TEXT_BYTES;

/// The latest accepted clipboard write and the count of accepted writes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Clipboard {
    text: String,
    seq: u64,
}

impl Clipboard {
    /// Count of accepted writes; `0` before the first one.
    pub(crate) const fn seq(&self) -> u64 {
        self.seq
    }

    /// The stored text when `seq` names the latest write.
    pub(crate) fn text(&self, seq: u64) -> Option<&str> {
        (seq == self.seq && seq != 0).then_some(self.text.as_str())
    }

    /// Applies `OSC 52 ; targets ; data`; anything invalid is ignored (TV-34).
    pub(crate) fn write(&mut self, targets: &[u8], data: &[u8]) {
        if !(targets.is_empty() || targets == b"c") {
            return;
        }
        // A read request `?` is not base64, so it is ignored here too.
        let Some(text) = decode_text(data) else {
            return;
        };
        self.text = text;
        self.seq = self.seq.saturating_add(1);
    }
}

fn decode_text(data: &[u8]) -> Option<String> {
    let bytes = decode_base64(data)?;
    if bytes.is_empty() || bytes.len() > MAX_CLIPBOARD_TEXT_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// Strict padded base64 of RFC 4648 section 4.
fn decode_base64(data: &[u8]) -> Option<Vec<u8>> {
    if !data.len().is_multiple_of(4) || data.len() / 4 > MAX_CLIPBOARD_TEXT_BYTES / 3 + 1 {
        return None;
    }
    let padding = data.iter().rev().take_while(|byte| **byte == b'=').count();
    if padding > 2 {
        return None;
    }
    let body = data.get(..data.len().saturating_sub(padding))?;
    let mut out = Vec::with_capacity(data.len() / 4 * 3);
    let (mut word, mut bits) = (0_u32, 0_u32);
    for byte in body {
        word = (word << 6) | u32::from(sextet(*byte)?);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((word >> bits) as u8);
            word &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn sextet(byte: u8) -> Option<u8> {
    Some(match byte {
        b'A'..=b'Z' => byte - b'A',
        b'a'..=b'z' => byte - b'a' + 26,
        b'0'..=b'9' => byte - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    })
}
