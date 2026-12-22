//! Canonical postcard payloads of the `workspace` RPC namespace exactly
//! per `docs/specs/app_sdk/14-workspace-rpc.md`.
//!
//! Request records encode fields in table order (WSR-2). Every method
//! response is a method-specific enum with variant `0 = ok` carrying the
//! method's ok payload and variant `1 = error` carrying [`WorkspaceError`]
//! (WSR-3); variant indices are append-only and never recycle (WSR-4).
//! Semantic validation order (WSR-9) and atomic application (WSR-14) are
//! worker-owner behavior and live outside this crate.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Method name of session creation: request [`SessionCreateRequest`],
/// response [`SessionCreateResponse`].
pub const METHOD_SESSION_CREATE: &str = "workspace.session.create";

/// Method name of session rename: request [`SessionRenameRequest`],
/// response [`SessionRenameResponse`].
pub const METHOD_SESSION_RENAME: &str = "workspace.session.rename";

/// Method name of session kill: request [`SessionKillRequest`],
/// response [`SessionKillResponse`].
pub const METHOD_SESSION_KILL: &str = "workspace.session.kill";

/// Method name of tab creation: request [`TabCreateRequest`], response
/// [`TabCreateResponse`].
pub const METHOD_TAB_CREATE: &str = "workspace.tab.create";

/// Method name of tab rename: request [`TabRenameRequest`], response
/// [`TabRenameResponse`].
pub const METHOD_TAB_RENAME: &str = "workspace.tab.rename";

/// Method name of tab close: request [`TabCloseRequest`], response
/// [`TabCloseResponse`].
pub const METHOD_TAB_CLOSE: &str = "workspace.tab.close";
/// Method name of tab kill: request [`TabKillRequest`], response
/// [`TabKillResponse`].
pub const METHOD_TAB_KILL: &str = "workspace.tab.kill";

/// Method name of placement attach: request [`PlacementAttachRequest`],
/// response [`PlacementAttachResponse`].
pub const METHOD_PLACEMENT_ATTACH: &str = "workspace.placement.attach";

/// Method name of placement detach: request [`PlacementDetachRequest`],
/// response [`PlacementDetachResponse`].
pub const METHOD_PLACEMENT_DETACH: &str = "workspace.placement.detach";

/// Request of `workspace.session.create` (WSR-2, WSPC-41).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCreateRequest {
    /// Id of the project the session belongs to, in the encoding of ID-25
    /// (WSPC-36).
    pub project: String,
    /// Session title; a display string that may be empty (WSPC-23).
    pub title: String,
}

/// Request of `workspace.session.rename` (WSR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRenameRequest {
    /// Id of the session to rename.
    pub session: String,
    /// New session title; a display string that may be empty (WSPC-23).
    pub title: String,
}

/// Request of `workspace.session.kill` (WSR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionKillRequest {
    /// Id of the session to remove.
    pub session: String,
}

/// Request of `workspace.tab.create` (WSR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabCreateRequest {
    /// Id of the session the tab is created in.
    pub session: String,
    /// Tab title; a display string that may be empty (WSPC-23).
    pub title: String,
}

/// Request of `workspace.tab.rename` (WSR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabRenameRequest {
    /// Id of the tab to rename.
    pub tab: String,
    /// New tab title; a display string that may be empty (WSPC-23).
    pub title: String,
}

/// Request of `workspace.tab.close` (WSR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabCloseRequest {
    /// Id of the tab to close.
    pub tab: String,
}

/// Request of `workspace.tab.kill` (WSR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabKillRequest {
    /// Id of the tab to force kill.
    pub tab: String,
}

/// Request of `workspace.placement.attach` (WSR-2). The v1 request has
/// no surface field because its surface is implicitly `main` (WSR-10).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacementAttachRequest {
    /// Id of the tab the placement attaches to.
    pub tab: String,
    /// Instance id in the encoding of ID-25.
    pub instance: String,
}

/// Request of `workspace.placement.detach` (WSR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacementDetachRequest {
    /// Id of the placement to remove.
    pub placement: String,
}

/// Response of `workspace.session.create`; variant order is normative
/// and append-only (WSR-3, WSR-4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionCreateResponse {
    /// Created session id.
    Ok(String),
    /// Application-level rejection.
    Error(WorkspaceError),
}

/// Response of `workspace.session.rename`; variant order is normative
/// and append-only (WSR-3, WSR-4). The `ok` payload is unit with no
/// bytes after the variant tag (WSR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionRenameResponse {
    /// Rename applied.
    Ok,
    /// Application-level rejection.
    Error(WorkspaceError),
}

/// Response of `workspace.session.kill`; variant order is normative
/// and append-only (WSR-3, WSR-4). The `ok` payload is unit with no
/// bytes after the variant tag (WSR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionKillResponse {
    /// Session removed.
    Ok,
    /// Application-level rejection.
    Error(WorkspaceError),
}

/// Response of `workspace.tab.create`; variant order is normative and
/// append-only (WSR-3, WSR-4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TabCreateResponse {
    /// Created tab id.
    Ok(String),
    /// Application-level rejection.
    Error(WorkspaceError),
}

/// Response of `workspace.tab.rename`; variant order is normative and
/// append-only (WSR-3, WSR-4). The `ok` payload is unit with no bytes
/// after the variant tag (WSR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TabRenameResponse {
    /// Rename applied.
    Ok,
    /// Application-level rejection.
    Error(WorkspaceError),
}

/// Response of `workspace.tab.close`; variant order is normative and
/// append-only (WSR-3, WSR-4). The `ok` payload is unit with no bytes
/// after the variant tag (WSR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TabCloseResponse {
    /// Tab closed.
    Ok,
    /// Application-level rejection.
    Error(WorkspaceError),
}

/// Response of `workspace.tab.kill`; variant order is normative and
/// append-only (WSR-3, WSR-4). The `ok` payload is unit with no bytes
/// after the variant tag (WSR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TabKillResponse {
    /// Tab removed and its unattached instances killed (WSPC-51).
    Ok,
    /// Application-level rejection.
    Error(WorkspaceError),
}

/// Response of `workspace.placement.attach`; variant order is normative
/// and append-only (WSR-3, WSR-4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlacementAttachResponse {
    /// Created placement id.
    Ok(String),
    /// Application-level rejection.
    Error(WorkspaceError),
}

/// Response of `workspace.placement.detach`; variant order is normative
/// and append-only (WSR-3, WSR-4). The `ok` payload is unit with no
/// bytes after the variant tag (WSR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlacementDetachResponse {
    /// Detach applied.
    Ok,
    /// Application-level rejection.
    Error(WorkspaceError),
}

/// Application error of every workspace method (WSR-7). Variant order is
/// normative byte-for-byte and append-only: `0 = unknown_session`,
/// `1 = unknown_tab`, `2 = unknown_placement`, `3 = unknown_instance`,
/// `4 = instance_closing`, `5 = incompatible_surface`,
/// `6 = duplicate_attachment`, `7 = bounds_exceeded`, `8 = unknown_project`,
/// `9 = project_mismatch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkspaceError {
    /// Referenced session id is absent.
    UnknownSession,
    /// Referenced tab id is absent.
    UnknownTab,
    /// Referenced placement id is absent.
    UnknownPlacement,
    /// Referenced instance id is absent from `/instances`.
    UnknownInstance,
    /// Referenced instance is in the `closing` phase.
    InstanceClosing,
    /// The instance's app does not serve the implicit `main` surface.
    IncompatibleSurface,
    /// The target tab already holds a placement of that instance.
    DuplicateAttachment,
    /// Applying the action would exceed the workspace bounds.
    BoundsExceeded,
    /// Referenced project id is absent from `/projects`.
    UnknownProject,
    /// A pane-mode instance's project differs from the target session's
    /// project (WSPC-39).
    ProjectMismatch,
}

/// Canonical-encoding failure of one workspace RPC payload.
///
/// A malformed request resets the call stream per `../core/03-rpc.md`
/// and never produces a [`WorkspaceError`] response (WSR-16).
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum RpcCodecError {
    /// Bytes are malformed, trailing, or non-canonical postcard.
    #[error("encoding is not canonical postcard")]
    Decode,
}

impl RpcCodecError {
    /// Stable machine-readable code for logs and RPC failure reporting.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Decode => "workspace_rpc.decode",
        }
    }
}

/// Canonical postcard encoding of one workspace RPC payload (WSR-1).
///
/// The value is serialized as-is; use [`decode_canonical`] for acceptance
/// decisions at wire boundaries.
#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for derived serde types: no IO, no custom serializer errors"
)]
pub fn encode_canonical<T: Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).expect("serializing to a Vec is infallible")
}

/// Decodes one canonical workspace RPC payload (WSR-1, WSR-6).
///
/// Canonicality is enforced by re-encoding and comparing bytes. Trailing
/// bytes, non-minimal varints, unknown enum variants, and malformed UTF-8
/// reject the complete payload as malformed.
///
/// # Errors
///
/// [`RpcCodecError::Decode`] for malformed or non-canonical bytes.
pub fn decode_canonical<T>(bytes: &[u8]) -> Result<T, RpcCodecError>
where
    T: Serialize + for<'de> Deserialize<'de>,
{
    let value: T = postcard::from_bytes(bytes).map_err(|_| RpcCodecError::Decode)?;
    if encode_canonical(&value) != bytes {
        return Err(RpcCodecError::Decode);
    }
    Ok(value)
}
