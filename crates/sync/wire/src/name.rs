//! Stream-name validation of SP-83, SP-84, and SP-85.

/// Largest accepted stream name in bytes (SP-85).
///
/// 256 is generous for path-like names such as `/instances/<id>/state` —
/// real segments name instances and nodes, not user data — while keeping
/// one `hello` frame far below `MAX_FRAME_LEN` of `docs/specs/core/03-rpc.md`.
pub const MAX_STREAM_NAME_BYTES: usize = 256;

/// Validates a stream name against SP-83, SP-84, and SP-85 exactly.
///
/// Valid: one leading `/`, then one or more non-empty segments joined by
/// single `/`; a segment is lowercase ASCII letters, digits, `-`, `_`,
/// starting with a letter or digit; the whole name is at most
/// [`MAX_STREAM_NAME_BYTES`] bytes. A violation resets the channel as an
/// incompatible peer (SP-85).
pub fn validate_stream_name(name: &str) -> bool {
    if name.len() > MAX_STREAM_NAME_BYTES {
        return false;
    }
    match name.strip_prefix('/') {
        Some(rest) => rest.split('/').all(valid_segment),
        None => false,
    }
}

fn valid_segment(segment: &str) -> bool {
    let mut bytes = segment.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}
