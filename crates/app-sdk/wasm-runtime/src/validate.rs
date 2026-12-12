use lattice_input_events::IE_MAX_EVENT_BYTES;
use lattice_sync_state::{Node, Registry, decode_node};
use lattice_workspace::is_valid_id_encoding;

use crate::bounds::{
    MAX_ACTIONS, MAX_ERROR_BYTES, MAX_INTENT_BYTES, MAX_METHOD_BYTES, MAX_STATE_BYTES,
};
use crate::error::WasmRuntimeError;
use crate::types::{Action, RenderEnv};

/// Validates only the ABI byte bound of complete state bytes.
///
/// Canonical root-node and schema validation are available through
/// [`decode_state_bytes`].
///
/// # Errors
///
/// [`WasmRuntimeError::Bound`] when the sequence exceeds `MAX_STATE_BYTES`.
pub fn validate_state_bytes(bytes: &[u8]) -> Result<(), WasmRuntimeError> {
    if bytes.len() > MAX_STATE_BYTES {
        return Err(WasmRuntimeError::Bound {
            what: "state-bytes",
        });
    }
    Ok(())
}

/// Decodes state bytes as the canonical complete root node of WR-31.
///
/// The caller supplies the registry registered for the owning instance
/// state stream's schema family and version. This function performs the
/// runtime byte bound before `lattice-sync-state` performs canonical decode,
/// structural validation, schema validation, and whole-tree validation.
///
/// # Errors
///
/// [`WasmRuntimeError::Bound`] when oversized, or
/// [`WasmRuntimeError::InvalidState`] when malformed, non-canonical, or
/// schema-invalid.
pub fn decode_state_bytes(bytes: &[u8], registry: &Registry) -> Result<Node, WasmRuntimeError> {
    validate_state_bytes(bytes)?;
    decode_node(bytes, registry).map_err(WasmRuntimeError::InvalidState)
}

/// Validates schema/ABI v1 runner `init` parameters (WR-30): exactly zero
/// bytes, never serialized shared state.
///
/// # Errors
///
/// [`WasmRuntimeError::NonEmptyInitParams`] for any nonzero byte sequence.
pub fn validate_init_params_v1(params: &[u8]) -> Result<(), WasmRuntimeError> {
    if params.is_empty() {
        Ok(())
    } else {
        Err(WasmRuntimeError::NonEmptyInitParams)
    }
}

/// Validates one guest-facing final action segment under PM-1 and PM-7.
///
/// The accepted grammar is nonempty lowercase ASCII letters, digits, and
/// `_`, with the first byte a letter or digit. Dots are rejected because
/// the guest never carries application id, instance id, or full wire method
/// (WA-13). The byte length is bounded by `MAX_METHOD_BYTES` (PM-11).
///
/// # Errors
///
/// [`WasmRuntimeError::Bound`], [`WasmRuntimeError::EmptyMethod`], or
/// [`WasmRuntimeError::InvalidMethodSegment`].
pub fn validate_action_segment(method: &str) -> Result<(), WasmRuntimeError> {
    if method.len() > MAX_METHOD_BYTES {
        return Err(WasmRuntimeError::Bound {
            what: "method-bytes",
        });
    }
    let Some(first) = method.bytes().next() else {
        return Err(WasmRuntimeError::EmptyMethod);
    };
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return Err(WasmRuntimeError::InvalidMethodSegment);
    }
    if method
        .bytes()
        .any(|byte| !byte.is_ascii_lowercase() && !byte.is_ascii_digit() && byte != b'_')
    {
        return Err(WasmRuntimeError::InvalidMethodSegment);
    }
    Ok(())
}

/// Validates one runner `intent` invocation's guest-facing method and opaque
/// payload bytes.
///
/// # Errors
///
/// The method error or [`WasmRuntimeError::Bound`] for an oversized payload.
pub fn validate_intent(method: &str, payload: &[u8]) -> Result<(), WasmRuntimeError> {
    validate_action_segment(method)?;
    if payload.len() > MAX_INTENT_BYTES {
        return Err(WasmRuntimeError::Bound {
            what: "intent-bytes",
        });
    }
    Ok(())
}

/// Validates one viewer action list in list order.
///
/// Every action carries only a final action segment and a payload bounded by
/// `MAX_INTENT_BYTES`; the list itself is bounded by `MAX_ACTIONS`.
///
/// # Errors
///
/// [`WasmRuntimeError::Bound`] or the first action validation error.
pub fn validate_actions(actions: &[Action]) -> Result<(), WasmRuntimeError> {
    if actions.len() > MAX_ACTIONS {
        return Err(WasmRuntimeError::Bound { what: "actions" });
    }
    for action in actions {
        validate_intent(&action.method, &action.payload)?;
    }
    Ok(())
}

/// Validates only the ABI byte bound of one input event passed to `handle`.
///
/// Input-event canonical encoding and payload semantics are owned by
/// `lattice-input-events`; this helper enforces the runtime boundary's
/// `IE_MAX_EVENT_BYTES` input cap before those bytes reach a guest.
///
/// # Errors
///
/// [`WasmRuntimeError::Bound`] when the sequence exceeds
/// `IE_MAX_EVENT_BYTES`.
pub fn validate_handle_event_bytes(bytes: &[u8]) -> Result<(), WasmRuntimeError> {
    if bytes.len() > IE_MAX_EVENT_BYTES {
        return Err(WasmRuntimeError::Bound {
            what: "event-bytes",
        });
    }
    Ok(())
}

/// Validates the byte bound of one guest-authored error string (WR-39).
///
/// Empty strings are valid; `str` already guarantees UTF-8.
///
/// # Errors
///
/// [`WasmRuntimeError::Bound`] when the string exceeds `MAX_ERROR_BYTES`.
pub fn validate_guest_error(error: &str) -> Result<(), WasmRuntimeError> {
    if error.len() > MAX_ERROR_BYTES {
        return Err(WasmRuntimeError::Bound {
            what: "error-bytes",
        });
    }
    Ok(())
}

/// Validates every ID-25 reference field of one render environment (WA-6).
///
/// Required `instance` is treated as ID-25 exactly like the optional
/// instance and project references. This helper validates encodings only;
/// focus-context consistency is deck composition behavior.
///
/// # Errors
///
/// [`WasmRuntimeError::InvalidIdEncoding`] naming the first invalid field.
pub fn validate_render_env(env: &RenderEnv) -> Result<(), WasmRuntimeError> {
    validate_id_field(&env.instance, "instance")?;
    validate_optional_id(env.project.as_deref(), "project")?;
    validate_optional_id(env.focused_instance.as_deref(), "focused_instance")?;
    validate_optional_id(env.focused_project.as_deref(), "focused_project")?;
    Ok(())
}

fn validate_optional_id(value: Option<&str>, field: &'static str) -> Result<(), WasmRuntimeError> {
    if let Some(value) = value {
        validate_id_field(value, field)?;
    }
    Ok(())
}

fn validate_id_field(value: &str, field: &'static str) -> Result<(), WasmRuntimeError> {
    if is_valid_id_encoding(value) {
        Ok(())
    } else {
        Err(WasmRuntimeError::InvalidIdEncoding { field })
    }
}
