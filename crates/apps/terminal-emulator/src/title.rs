use crate::bounds::MAX_TITLE_BYTES;

/// Strips forbidden control characters and truncates to a UTF-8 boundary.
///
/// Removes U+0000–U+001F, U+007F, and U+0080–U+009F, then keeps the longest
/// UTF-8 prefix of at most `MAX_TITLE_BYTES` without splitting a scalar.
pub(crate) fn sanitize_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_TITLE_BYTES));
    for scalar in raw.chars() {
        if is_title_control(scalar) {
            continue;
        }
        if out.len().saturating_add(scalar.len_utf8()) > MAX_TITLE_BYTES {
            break;
        }
        out.push(scalar);
    }
    out
}

fn is_title_control(scalar: char) -> bool {
    matches!(
        scalar,
        '\u{0000}'..='\u{001f}' | '\u{007f}' | '\u{0080}'..='\u{009f}'
    )
}

/// Converts raw OSC bytes to a sanitized title, replacing invalid UTF-8.
pub(crate) fn title_from_osc_bytes(bytes: &[u8]) -> String {
    let lossy = String::from_utf8_lossy(bytes);
    sanitize_title(&lossy)
}
