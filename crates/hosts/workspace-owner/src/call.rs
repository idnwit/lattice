//! Decoded workspace calls and their method-specific answers
//! (`docs/specs/app_sdk/14-workspace-rpc.md`).

use lattice_workspace::{
    METHOD_PLACEMENT_ATTACH, METHOD_PLACEMENT_DETACH, METHOD_SESSION_CREATE, METHOD_TAB_CREATE,
    PlacementAttachRequest, PlacementAttachResponse, PlacementDetachRequest,
    PlacementDetachResponse, SessionCreateRequest, SessionCreateResponse, TabCreateRequest,
    TabCreateResponse, WorkspaceError, decode_canonical, encode_canonical,
};

/// Every method of the `workspace` namespace, in the WSR method table order.
pub const WORKSPACE_METHODS: [&str; 4] = [
    METHOD_SESSION_CREATE,
    METHOD_TAB_CREATE,
    METHOD_PLACEMENT_ATTACH,
    METHOD_PLACEMENT_DETACH,
];

/// One decoded workspace action request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceCall {
    /// `workspace.session.create`.
    SessionCreate(SessionCreateRequest),
    /// `workspace.tab.create`.
    TabCreate(TabCreateRequest),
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
            METHOD_TAB_CREATE => Self::TabCreate(decode_canonical(payload).ok()?),
            METHOD_PLACEMENT_ATTACH => Self::PlacementAttach(decode_canonical(payload).ok()?),
            METHOD_PLACEMENT_DETACH => Self::PlacementDetach(decode_canonical(payload).ok()?),
            _ => return None,
        };
        Some(call)
    }

    /// The answer of this call's method for `outcome`: the created record id
    /// (unused by detach) or the rejection (WSR-3).
    pub(crate) fn answer(&self, outcome: Result<String, WorkspaceError>) -> WorkspaceAnswer {
        match (self, outcome) {
            (Self::SessionCreate(_), Ok(id)) => {
                WorkspaceAnswer::SessionCreate(SessionCreateResponse::Ok(id))
            }
            (Self::SessionCreate(_), Err(error)) => {
                WorkspaceAnswer::SessionCreate(SessionCreateResponse::Error(error))
            }
            (Self::TabCreate(_), Ok(id)) => WorkspaceAnswer::TabCreate(TabCreateResponse::Ok(id)),
            (Self::TabCreate(_), Err(error)) => {
                WorkspaceAnswer::TabCreate(TabCreateResponse::Error(error))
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
    /// Response of `workspace.tab.create`.
    TabCreate(TabCreateResponse),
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
            Self::TabCreate(response) => encode_canonical(response),
            Self::PlacementAttach(response) => encode_canonical(response),
            Self::PlacementDetach(response) => encode_canonical(response),
        }
    }

    /// The rejection, when the action was refused.
    pub fn error(&self) -> Option<WorkspaceError> {
        match self {
            Self::SessionCreate(SessionCreateResponse::Error(error))
            | Self::TabCreate(TabCreateResponse::Error(error))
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
