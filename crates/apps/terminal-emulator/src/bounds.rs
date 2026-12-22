/// Rows retained in the runner-private scrollback ring (`MAX_SCROLLBACK_ROWS`).
pub const MAX_SCROLLBACK_ROWS: usize = 10_000;
/// Rows returned by one scrollback page query (`MAX_SCROLLBACK_PAGE`).
pub const MAX_SCROLLBACK_PAGE: usize = 64;
/// Largest synced terminal title in UTF-8 bytes (`MAX_TITLE_BYTES`).
pub const MAX_TITLE_BYTES: usize = 1024;
/// Reply bytes held until drained (`MAX_REPLY_BYTES`).
pub const MAX_REPLY_BYTES: usize = 16_384;
/// Saved keyboard flag entries per screen (`MAX_KEYBOARD_STACK`).
pub const MAX_KEYBOARD_STACK: usize = 16;

/// Longest clipboard text: `MAX_EFFECT_PAYLOAD_BYTES` less the 3-byte length
/// prefix of the `write_clipboard` payload (TV-32, TV-34).
pub const MAX_CLIPBOARD_TEXT_BYTES: usize = 65_536 - 3;

/// Fixed parser buffer for one OSC string; bounds untrusted output memory.
/// It holds `52`, the target, and the base64 of `MAX_CLIPBOARD_TEXT_BYTES` with room
/// to spare, so a string the parser truncates decodes over the bound.
pub(crate) const OSC_RAW_BUF_SIZE: usize = 3 + MAX_CLIPBOARD_TEXT_BYTES.div_ceil(3) * 4 + 4;

const _: () = {
    assert!(MAX_SCROLLBACK_ROWS == 10_000);
    assert!(MAX_SCROLLBACK_PAGE == 64);
    assert!(MAX_TITLE_BYTES == 1024);
    assert!(MAX_KEYBOARD_STACK == 16);
    assert!(MAX_REPLY_BYTES == 16_384);
};
