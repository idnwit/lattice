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

/// Fixed parser buffer for one OSC string; bounds untrusted output memory.
pub(crate) const OSC_RAW_BUF_SIZE: usize = 8192;

const _: () = {
    assert!(MAX_SCROLLBACK_ROWS == 10_000);
    assert!(MAX_SCROLLBACK_PAGE == 64);
    assert!(MAX_TITLE_BYTES == 1024);
    assert!(MAX_KEYBOARD_STACK == 16);
    assert!(MAX_REPLY_BYTES == 16_384);
};
