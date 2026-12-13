//! Parser for app intent wire methods of PM-7 and PM-8: the shape
//! `app.<app-id>.<iid>.<action>`.

use lattice_workspace::InstanceId;

use crate::error::WasmRuntimeError;
use crate::validate::validate_action_segment;

/// A parsed app intent wire method (PM-7): namespace `app`, application id
/// of one or more PM-1 segments joined canonically with `.`, one ID-25
/// instance id, and the final PM-1 action segment.
///
/// Parsing is unambiguous per PM-8: `<action>` is the final segment and
/// `<iid>` is the penultimate segment. The application id has no byte bound
/// here; PM-11 leaves that bound to the owning app specification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIntentMethod {
    /// Canonical application id: PM-1 segments joined with `.`.
    pub app_id: String,
    /// Validated instance id in the encoding of ID-25.
    pub iid: InstanceId,
    /// Final action segment, valid under PM-1 and bounded by PM-11.
    pub action: String,
}

fn is_valid_pm1_segment(segment: &str) -> bool {
    let Some(first) = segment.bytes().next() else {
        return false;
    };
    (first.is_ascii_lowercase() || first.is_ascii_digit())
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// Whether `app_id` is an application id of PM-7: one or more nonempty PM-1
/// segments joined by `.`.
///
/// The check carries no byte bound because PM-11 leaves that bound to the
/// owning app specification.
pub fn is_valid_app_id(app_id: &str) -> bool {
    app_id.split('.').all(is_valid_pm1_segment)
}

/// Parses one app intent wire method under PM-7, PM-8, and PM-11.
///
/// The method splits on `.` exactly: every segment must be nonempty, the
/// first segment must be `app`, the final segment is validated with
/// [`validate_action_segment`], and the penultimate segment must be a valid
/// ID-25 encoding. All middle segments are PM-1 application-id segments;
/// they join canonically with `.` and carry no byte bound because PM-11
/// leaves the application-id bound to the owning app specification.
///
/// # Errors
///
/// - [`WasmRuntimeError::InvalidWireMethod`] when there are fewer than four
///   segments, the first segment is not `app`, or any segment is empty.
/// - [`WasmRuntimeError::InvalidMethodSegment`] when an application-id
///   segment violates the PM-1 grammar.
/// - [`WasmRuntimeError::InvalidIdEncoding`] with field `iid` when the
///   penultimate segment is not a valid ID-25 encoding.
/// - The [`validate_action_segment`] error for an over-bound or
///   grammar-invalid final action segment.
pub fn parse_app_intent_method(method: &str) -> Result<AppIntentMethod, WasmRuntimeError> {
    let segments: Vec<&str> = method.split('.').collect();
    if segments.len() < 4 {
        return Err(WasmRuntimeError::InvalidWireMethod);
    }
    if segments[0] != "app" {
        return Err(WasmRuntimeError::InvalidWireMethod);
    }
    if segments.iter().any(|segment| segment.is_empty()) {
        return Err(WasmRuntimeError::InvalidWireMethod);
    }
    let app_segments = &segments[1..segments.len() - 2];
    for segment in app_segments {
        if !is_valid_pm1_segment(segment) {
            return Err(WasmRuntimeError::InvalidMethodSegment);
        }
    }
    let iid_encoding = segments[segments.len() - 2];
    let Some(iid) = InstanceId::new(iid_encoding) else {
        return Err(WasmRuntimeError::InvalidIdEncoding { field: "iid" });
    };
    let action = segments[segments.len() - 1];
    validate_action_segment(action)?;
    Ok(AppIntentMethod {
        app_id: app_segments.join("."),
        iid,
        action: action.to_owned(),
    })
}
