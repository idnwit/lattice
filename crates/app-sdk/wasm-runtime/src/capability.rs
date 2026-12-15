//! Capability boundary validation for effects, queries, settings snapshots,
//! and state deltas of 1.1.0.

use serde::{Deserialize, Serialize};

use crate::bounds::{
    MAX_EFFECT_PAYLOAD_BYTES, MAX_INTENT_BYTES, MAX_QUERY_RESPONSE_BYTES,
    MAX_SETTINGS_SNAPSHOT_BYTES, MAX_SNAPSHOT_BYTES,
};
use crate::error::WasmRuntimeError;
use crate::validate::validate_action_segment;

/// Canonical postcard record of the `notify` effect payload (EF-4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifyEffect {
    title: String,
    body: String,
}

impl NotifyEffect {
    /// Creates a validated notify payload record.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::Bound`] when the canonical payload exceeds
    /// `MAX_EFFECT_PAYLOAD_BYTES`.
    pub fn try_new(title: String, body: String) -> Result<Self, WasmRuntimeError> {
        let value = Self { title, body };
        if encode_notify(&value).len() > MAX_EFFECT_PAYLOAD_BYTES {
            return Err(WasmRuntimeError::Bound {
                what: "effect-payload-bytes",
            });
        }
        Ok(value)
    }

    /// The notification title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The notification body.
    pub fn body(&self) -> &str {
        &self.body
    }
}

/// One validated viewer effect call decoded from its uniform envelope
/// (EF-4, EF-5, EF-25).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EffectCall {
    /// Replace the deck clipboard with plain text.
    WriteClipboard(String),
    /// Show one system notification.
    Notify(NotifyEffect),
    /// Open one URI or project-relative path with the system handler.
    Open(String),
}

/// Parses and validates one viewer `effects-host.effect` call (EF-25, EF-26).
///
/// Returns a stable error token on an unknown method, over-bound payload, or
/// malformed/non-canonical postcard payload.
///
/// # Errors
///
/// `"unknown-effect"`, `"effect-payload-too-large"`, or
/// `"invalid-effect-payload"`.
pub fn parse_effect_call(method: &str, payload: &[u8]) -> Result<EffectCall, &'static str> {
    if payload.len() > MAX_EFFECT_PAYLOAD_BYTES {
        return Err("effect-payload-too-large");
    }
    match method {
        "write_clipboard" => decode_string_payload(payload)
            .map(EffectCall::WriteClipboard)
            .map_err(|()| "invalid-effect-payload"),
        "open" => decode_string_payload(payload)
            .map(EffectCall::Open)
            .map_err(|()| "invalid-effect-payload"),
        "notify" => decode_notify_payload(payload)
            .map(EffectCall::Notify)
            .map_err(|()| "invalid-effect-payload"),
        _ => Err("unknown-effect"),
    }
}

/// Validates one viewer `effects-host.effect` call (EF-25, EF-26).
///
/// Returns a stable error token on an unknown method, over-bound payload, or
/// malformed/non-canonical postcard payload.
///
/// # Errors
///
/// `"unknown-effect"`, `"effect-payload-too-large"`, or
/// `"invalid-effect-payload"`.
pub fn validate_effect_call(method: &str, payload: &[u8]) -> Result<(), &'static str> {
    parse_effect_call(method, payload).map(|_| ())
}

fn decode_string_payload(payload: &[u8]) -> Result<String, ()> {
    let text: String = postcard::from_bytes(payload).map_err(|_| ())?;
    if encode_string(&text) != payload {
        return Err(());
    }
    Ok(text)
}

fn decode_notify_payload(payload: &[u8]) -> Result<NotifyEffect, ()> {
    let value: NotifyEffect = postcard::from_bytes(payload).map_err(|_| ())?;
    if value.title.len() + value.body.len() > MAX_EFFECT_PAYLOAD_BYTES
        || encode_notify(&value) != payload
    {
        return Err(());
    }
    Ok(value)
}

/// Canonical postcard encoding of one string effect payload.
#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for derived serde types: no IO, no custom serializer errors"
)]
pub fn encode_string(text: &str) -> Vec<u8> {
    postcard::to_allocvec(text).expect("serializing to a Vec is infallible")
}

/// Canonical postcard encoding of a `notify` effect payload.
#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for derived serde types: no IO, no custom serializer errors"
)]
pub fn encode_notify(value: &NotifyEffect) -> Vec<u8> {
    postcard::to_allocvec(value).expect("serializing to a Vec is infallible")
}

/// Validates a viewer `query-host.query` request (WH-67).
///
/// # Errors
///
/// [`WasmRuntimeError::EmptyMethod`], [`WasmRuntimeError::InvalidMethodSegment`],
/// or [`WasmRuntimeError::Bound`] with `what = "method-bytes"` or
/// `"query-request-bytes"`.
pub fn validate_query_call(method: &str, payload: &[u8]) -> Result<(), WasmRuntimeError> {
    validate_action_segment(method)?;
    if payload.len() > MAX_INTENT_BYTES {
        return Err(WasmRuntimeError::Bound {
            what: "query-request-bytes",
        });
    }
    Ok(())
}

/// Validates one runner `query` response bound (WH-66, WA-23).
///
/// # Errors
///
/// [`WasmRuntimeError::Bound`] with `what = "query-response-bytes"`.
pub fn validate_query_response(bytes: &[u8]) -> Result<(), WasmRuntimeError> {
    if bytes.len() > MAX_QUERY_RESPONSE_BYTES {
        return Err(WasmRuntimeError::Bound {
            what: "query-response-bytes",
        });
    }
    Ok(())
}

/// Validates one viewer settings snapshot bound (ST-37, WA-23).
///
/// # Errors
///
/// [`WasmRuntimeError::Bound`] with `what = "settings-snapshot-bytes"`.
pub fn validate_settings_snapshot_bytes(bytes: &[u8]) -> Result<(), WasmRuntimeError> {
    if bytes.len() > MAX_SETTINGS_SNAPSHOT_BYTES {
        return Err(WasmRuntimeError::Bound {
            what: "settings-snapshot-bytes",
        });
    }
    Ok(())
}

/// Validates one runner `state-delta` output bound (WA-23).
///
/// # Errors
///
/// [`WasmRuntimeError::Bound`] with `what = "state-delta-bytes"`.
pub fn validate_state_delta_bytes(bytes: &[u8]) -> Result<(), WasmRuntimeError> {
    if bytes.len() > MAX_SNAPSHOT_BYTES {
        return Err(WasmRuntimeError::Bound {
            what: "state-delta-bytes",
        });
    }
    Ok(())
}
