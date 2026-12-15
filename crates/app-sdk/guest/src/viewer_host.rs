//! 1.1.0 viewer host capability calls: settings, effects, and queries.

use crate::abi::v1_1::viewer_v1_1::lattice::app::{effects_host, query_host, settings_host};

/// Fetches the viewer's own canonical `SettingsSnapshot` bytes (ST-38).
pub fn settings_snapshot() -> Vec<u8> {
    settings_host::settings_snapshot()
}

/// Invokes one uniform viewer effect (EF-4, EF-25).
///
/// # Errors
///
/// The host error string for an unknown method or malformed payload.
pub fn effect(method: &str, payload: &[u8]) -> Result<(), String> {
    effects_host::effect(method, payload)
}

/// Invokes the `write_clipboard` effect with plain text (EF-5).
///
/// # Errors
///
/// The host error string when the call is refused.
pub fn write_clipboard(text: &str) -> Result<(), String> {
    effect(
        "write_clipboard",
        &crate::process::encode_string_payload(text),
    )
}

/// Invokes the `notify` effect with a title and body (EF-5).
///
/// # Errors
///
/// The host error string when the call is refused.
pub fn notify(title: &str, body: &str) -> Result<(), String> {
    effect(
        "notify",
        &crate::process::encode_notify_payload(title, body),
    )
}

/// Invokes the `open` effect with a URI or project-relative path (EF-5).
///
/// # Errors
///
/// The host error string when the call is refused.
pub fn open(target: &str) -> Result<(), String> {
    effect("open", &crate::process::encode_string_payload(target))
}

/// Queues one read-only app query with the final action segment (WH-67).
///
/// # Errors
///
/// The host error string when another query is pending or the request is
/// malformed.
pub fn query(method: &str, payload: &[u8]) -> Result<(), String> {
    query_host::query(method, payload)
}

/// Alias of [`query`] emphasizing queue semantics.
///
/// # Errors
///
/// The host error string when another query is pending or the request is
/// malformed.
pub fn queue_query(method: &str, payload: &[u8]) -> Result<(), String> {
    query(method, payload)
}
