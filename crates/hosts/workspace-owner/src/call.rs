//! Decoded workspace calls and their method-specific answers
//! (`docs/specs/app_sdk/14-workspace-rpc.md`).

use lattice_workspace::{
    METHOD_PLACEMENT_ATTACH, METHOD_PLACEMENT_DETACH, METHOD_SESSION_CREATE, METHOD_SESSION_KILL,
    METHOD_SESSION_RENAME, METHOD_TAB_CLOSE, METHOD_TAB_CREATE, METHOD_TAB_KILL, METHOD_TAB_RENAME,
    PlacementAttachRequest, PlacementAttachResponse, PlacementDetachRequest,
    PlacementDetachResponse, SessionCreateRequest, SessionCreateResponse, SessionKillRequest,
    SessionKillResponse, SessionRenameRequest, SessionRenameResponse, TabCloseRequest,
    TabCloseResponse, TabCreateRequest, TabCreateResponse, TabKillRequest, TabKillResponse,
    TabRenameRequest, TabRenameResponse, WorkspaceError, decode_canonical, encode_canonical,
};

/// Every method of the `workspace` namespace, in the WSR method table order.
pub const WORKSPACE_METHODS: [&str; 9] = [
    METHOD_SESSION_CREATE,
    METHOD_SESSION_RENAME,
    METHOD_SESSION_KILL,
    METHOD_TAB_CREATE,
    METHOD_TAB_RENAME,
    METHOD_TAB_CLOSE,
    METHOD_TAB_KILL,
    METHOD_PLACEMENT_ATTACH,
    METHOD_PLACEMENT_DETACH,
];

/// One decoded workspace action request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceCall {
    /// `workspace.session.create`.
    SessionCreate(SessionCreateRequest),
    /// `workspace.session.rename`.
    SessionRename(SessionRenameRequest),
    /// `workspace.session.kill`.
    SessionKill(SessionKillRequest),
    /// `workspace.tab.create`.
    TabCreate(TabCreateRequest),
    /// `workspace.tab.rename`.
    TabRename(TabRenameRequest),
    /// `workspace.tab.close`.
    TabClose(TabCloseRequest),
    /// `workspace.tab.kill`.
    TabKill(TabKillRequest),
    /// `workspace.placement.attach`.
    PlacementAttach(PlacementAttachRequest),
    /// `workspace.placement.detach`.
    PlacementDetach(PlacementDetachRequest),
}

impl WorkspaceCall {
    /// Decodes the canonical request of `method`.
    ///
    /// `None` for a method outside [`WORKSPACE_METHODS`] or a malformed
    /// request; the caller resets the call stream and never answers with a
    /// `WorkspaceError` (WSR-6, WSR-16).
    pub fn decode(method: &str, payload: &[u8]) -> Option<Self> {
        let call = match method {
            METHOD_SESSION_CREATE => Self::SessionCreate(decode_canonical(payload).ok()?),
            METHOD_SESSION_RENAME => Self::SessionRename(decode_canonical(payload).ok()?),
            METHOD_SESSION_KILL => Self::SessionKill(decode_canonical(payload).ok()?),
            METHOD_TAB_CREATE => Self::TabCreate(decode_canonical(payload).ok()?),
            METHOD_TAB_RENAME => Self::TabRename(decode_canonical(payload).ok()?),
            METHOD_TAB_CLOSE => Self::TabClose(decode_canonical(payload).ok()?),
            METHOD_TAB_KILL => Self::TabKill(decode_canonical(payload).ok()?),
            METHOD_PLACEMENT_ATTACH => Self::PlacementAttach(decode_canonical(payload).ok()?),
            METHOD_PLACEMENT_DETACH => Self::PlacementDetach(decode_canonical(payload).ok()?),
            _ => return None,
        };
        Some(call)
    }

    /// The answer of this call's method for `outcome`: the created record id
    /// (unused by unit-ok actions) or the rejection (WSR-3).
    pub(crate) fn answer(&self, outcome: Result<String, WorkspaceError>) -> WorkspaceAnswer {
        match (self, outcome) {
            (Self::SessionCreate(_), Ok(id)) => {
                WorkspaceAnswer::SessionCreate(SessionCreateResponse::Ok(id))
            }
            (Self::SessionCreate(_), Err(error)) => {
                WorkspaceAnswer::SessionCreate(SessionCreateResponse::Error(error))
            }
            (Self::SessionRename(_), Ok(_)) => {
                WorkspaceAnswer::SessionRename(SessionRenameResponse::Ok)
            }
            (Self::SessionRename(_), Err(error)) => {
                WorkspaceAnswer::SessionRename(SessionRenameResponse::Error(error))
            }
            (Self::SessionKill(_), Ok(_)) => WorkspaceAnswer::SessionKill(SessionKillResponse::Ok),
            (Self::SessionKill(_), Err(error)) => {
                WorkspaceAnswer::SessionKill(SessionKillResponse::Error(error))
            }
            (Self::TabCreate(_), Ok(id)) => WorkspaceAnswer::TabCreate(TabCreateResponse::Ok(id)),
            (Self::TabCreate(_), Err(error)) => {
                WorkspaceAnswer::TabCreate(TabCreateResponse::Error(error))
            }
            (Self::TabRename(_), Ok(_)) => WorkspaceAnswer::TabRename(TabRenameResponse::Ok),
            (Self::TabRename(_), Err(error)) => {
                WorkspaceAnswer::TabRename(TabRenameResponse::Error(error))
            }
            (Self::TabClose(_), Ok(_)) => WorkspaceAnswer::TabClose(TabCloseResponse::Ok),
            (Self::TabClose(_), Err(error)) => {
                WorkspaceAnswer::TabClose(TabCloseResponse::Error(error))
            }
            (Self::TabKill(_), Ok(_)) => WorkspaceAnswer::TabKill(TabKillResponse::Ok),
            (Self::TabKill(_), Err(error)) => {
                WorkspaceAnswer::TabKill(TabKillResponse::Error(error))
            }
            (Self::PlacementAttach(_), Ok(id)) => {
                WorkspaceAnswer::PlacementAttach(PlacementAttachResponse::Ok(id))
            }
            (Self::PlacementAttach(_), Err(error)) => {
                WorkspaceAnswer::PlacementAttach(PlacementAttachResponse::Error(error))
            }
            (Self::PlacementDetach(_), Ok(_)) => {
                WorkspaceAnswer::PlacementDetach(PlacementDetachResponse::Ok)
            }
            (Self::PlacementDetach(_), Err(error)) => {
                WorkspaceAnswer::PlacementDetach(PlacementDetachResponse::Error(error))
            }
        }
    }
}

/// The method-specific response of one handled call (WSR-3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceAnswer {
    /// Response of `workspace.session.create`.
    SessionCreate(SessionCreateResponse),
    /// Response of `workspace.session.rename`.
    SessionRename(SessionRenameResponse),
    /// Response of `workspace.session.kill`.
    SessionKill(SessionKillResponse),
    /// Response of `workspace.tab.create`.
    TabCreate(TabCreateResponse),
    /// Response of `workspace.tab.rename`.
    TabRename(TabRenameResponse),
    /// Response of `workspace.tab.close`.
    TabClose(TabCloseResponse),
    /// Response of `workspace.tab.kill`.
    TabKill(TabKillResponse),
    /// Response of `workspace.placement.attach`.
    PlacementAttach(PlacementAttachResponse),
    /// Response of `workspace.placement.detach`.
    PlacementDetach(PlacementDetachResponse),
}

impl WorkspaceAnswer {
    /// The canonical postcard response bytes (WSR-1).
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::SessionCreate(response) => encode_canonical(response),
            Self::SessionRename(response) => encode_canonical(response),
            Self::SessionKill(response) => encode_canonical(response),
            Self::TabCreate(response) => encode_canonical(response),
            Self::TabRename(response) => encode_canonical(response),
            Self::TabClose(response) => encode_canonical(response),
            Self::TabKill(response) => encode_canonical(response),
            Self::PlacementAttach(response) => encode_canonical(response),
            Self::PlacementDetach(response) => encode_canonical(response),
        }
    }

    /// The rejection, when the action was refused.
    pub fn error(&self) -> Option<WorkspaceError> {
        match self {
            Self::SessionCreate(SessionCreateResponse::Error(error))
            | Self::SessionRename(SessionRenameResponse::Error(error))
            | Self::SessionKill(SessionKillResponse::Error(error))
            | Self::TabCreate(TabCreateResponse::Error(error))
            | Self::TabRename(TabRenameResponse::Error(error))
            | Self::TabClose(TabCloseResponse::Error(error))
            | Self::TabKill(TabKillResponse::Error(error))
            | Self::PlacementAttach(PlacementAttachResponse::Error(error))
            | Self::PlacementDetach(PlacementDetachResponse::Error(error)) => Some(*error),
            _ => None,
        }
    }

    /// The id of the created session, tab, or placement, when one was.
    pub fn created(&self) -> Option<&str> {
        match self {
            Self::SessionCreate(SessionCreateResponse::Ok(id))
            | Self::TabCreate(TabCreateResponse::Ok(id))
            | Self::PlacementAttach(PlacementAttachResponse::Ok(id)) => Some(id),
            _ => None,
        }
    }
}
