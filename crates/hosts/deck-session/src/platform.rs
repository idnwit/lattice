//! Typed platform RPC call plumbing: the deck role of the unary methods of
//! `docs/specs/app_sdk/13-platform-methods.md` for projects, workspaces,
//! and instances.
//!
//! Every start method returns a oneshot receiver plus a [`DeckTask`] the
//! caller runs on the executor of its choice, exactly like the intent and
//! fetch plumbing of the session: the UI-thread owner never blocks. Request
//! bytes encode canonical postcard per WSR-1, PJR-1, and IR-1; response
//! bytes decode through the canonical codec, so non-canonical or
//! undecodable answers resolve as [`PlatformOutcome::Malformed`], never as
//! a typed error. Transport failures and resets resolve as
//! [`PlatformOutcome::Transport`]. Nothing here mutates the model, retries,
//! or sequences actions; callers decide what a confirmed outcome means.

use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_workspace::{
    InstanceCloseRequest, InstanceCloseResponse, InstanceCreateRequest, InstanceCreateResponse,
    InstanceError, METHOD_INSTANCE_CLOSE, METHOD_INSTANCE_CREATE, METHOD_PLACEMENT_ATTACH,
    METHOD_PLACEMENT_DETACH, METHOD_PROJECT_CREATE, METHOD_PROJECT_REMOVE, METHOD_PROJECT_RENAME,
    METHOD_SESSION_CREATE, METHOD_SESSION_KILL, METHOD_SESSION_RENAME, METHOD_TAB_CLOSE,
    METHOD_TAB_CREATE, METHOD_TAB_KILL, METHOD_TAB_RENAME, PlacementAttachRequest,
    PlacementAttachResponse, PlacementDetachRequest, PlacementDetachResponse, ProjectCreateRequest,
    ProjectCreateResponse, ProjectError, ProjectRemoveRequest, ProjectRemoveResponse,
    ProjectRenameRequest, ProjectRenameResponse, SessionCreateRequest, SessionCreateResponse,
    SessionKillRequest, SessionKillResponse, SessionRenameRequest, SessionRenameResponse,
    TabCloseRequest, TabCloseResponse, TabCreateRequest, TabCreateResponse, TabKillRequest,
    TabKillResponse, TabRenameRequest, TabRenameResponse, WorkspaceError, decode_canonical,
    encode_canonical,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::oneshot;

use crate::task::DeckTask;

/// Final outcome of one platform call as seen by the deck.
///
/// `T` is the method's `ok` payload type, `E` its typed application error.
/// Only `Ok` and `Rejected` come from a canonically decoding response;
/// `Malformed` and `Transport` never carry payload or error types, so no
/// failure can be mistaken for a confirmed answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformOutcome<T, E> {
    /// The worker answered `ok` with the method's payload.
    ///
    /// This is only the RPC-level answer; authoritative effects arrive
    /// through confirmed replicas (PJ-32, WSPC-12, IR-17).
    Ok(T),
    /// The worker answered with the method's typed application error.
    /// Like `Ok`, this is not authoritative model state by itself.
    Rejected(E),
    /// The answer bytes failed canonical postcard or type-shape decoding.
    ///
    /// A canonically valid answer is the only source of `Ok` and
    /// `Rejected`; malformed bytes are never coerced into either.
    Malformed,
    /// The call reset or failed in transport before a response frame.
    ///
    /// This never proves the worker did not apply the action: the action may
    /// have been applied before the response was lost. Dropping the call task
    /// is local abandonment rather than cancellation and only closes the
    /// receiver; callers treat that closed receiver as unknown/transport-class
    /// outcome themselves.
    Transport,
}

/// The receiver half of one started platform call.
pub type CallReceiver<T, E> = oneshot::Receiver<PlatformOutcome<T, E>>;

/// Flattens a method response enum into its `ok` payload or typed error.
trait Flatten {
    type Ok;
    type Error;
    fn flatten(self) -> Result<Self::Ok, Self::Error>;
}

macro_rules! flatten {
    ($response:ident, $ok:ty, $error:ty) => {
        impl Flatten for $response {
            type Ok = $ok;
            type Error = $error;

            fn flatten(self) -> Result<$ok, $error> {
                match self {
                    $response::Ok(payload) => Ok(payload),
                    $response::Error(error) => Err(error),
                }
            }
        }
    };
    (unit $response:ident, $error:ty) => {
        impl Flatten for $response {
            type Ok = ();
            type Error = $error;

            fn flatten(self) -> Result<(), $error> {
                match self {
                    $response::Ok => Ok(()),
                    $response::Error(error) => Err(error),
                }
            }
        }
    };
}

flatten!(ProjectCreateResponse, String, ProjectError);
flatten!(unit ProjectRenameResponse, ProjectError);
flatten!(unit ProjectRemoveResponse, ProjectError);
flatten!(SessionCreateResponse, String, WorkspaceError);
flatten!(unit SessionRenameResponse, WorkspaceError);
flatten!(unit SessionKillResponse, WorkspaceError);
flatten!(TabCreateResponse, String, WorkspaceError);
flatten!(unit TabRenameResponse, WorkspaceError);
flatten!(unit TabCloseResponse, WorkspaceError);
flatten!(unit TabKillResponse, WorkspaceError);
flatten!(PlacementAttachResponse, String, WorkspaceError);
flatten!(unit PlacementDetachResponse, WorkspaceError);
flatten!(InstanceCreateResponse, String, InstanceError);
flatten!(unit InstanceCloseResponse, InstanceError);

/// Typed client of the project, workspace, and instance unary RPC methods
/// of one worker connection. Package inventory and transfer retain their
/// specialized plumbing in `fetch.rs`.
///
/// Construction performs no I/O. Each start method clones the connection,
/// encodes the canonical request bytes up front, and hands back a receiver
/// plus a [`DeckTask`]; the task performs the call and reports exactly one
/// outcome. Dropping the receiver lets the task finish silently.
///
/// Dropping the task is local abandonment, not cancellation: caller-visibly
/// it closes the receiver, while wire teardown is implementation-specific and
/// is not guaranteed cancellation. The request may already have been applied.
/// The current
/// RPC transport cannot reset a call after its request side finished, so a
/// caller that needs the answer keeps the task until completion on a live
/// connection and treats a closed receiver as an unknown transport-class
/// outcome, never as proof that the action did not apply.
pub struct PlatformRpc<C> {
    rpc: RpcConn<C>,
}

impl<C> PlatformRpc<C> {
    /// Wraps the worker connection; cheap to construct per use site.
    pub const fn new(rpc: RpcConn<C>) -> Self {
        Self { rpc }
    }
}

impl<C> PlatformRpc<C>
where
    C: ReliableConn + Clone + Sync + 'static,
{
    /// Starts `project.create` (PJR-3).
    pub fn project_create(
        &self,
        request: ProjectCreateRequest,
    ) -> (CallReceiver<String, ProjectError>, DeckTask) {
        self.start::<_, ProjectCreateResponse>(METHOD_PROJECT_CREATE, &request)
    }

    /// Starts `project.rename` (PJR-3).
    pub fn project_rename(
        &self,
        request: ProjectRenameRequest,
    ) -> (CallReceiver<(), ProjectError>, DeckTask) {
        self.start::<_, ProjectRenameResponse>(METHOD_PROJECT_RENAME, &request)
    }

    /// Starts `project.remove` (PJR-3).
    pub fn project_remove(
        &self,
        request: ProjectRemoveRequest,
    ) -> (CallReceiver<(), ProjectError>, DeckTask) {
        self.start::<_, ProjectRemoveResponse>(METHOD_PROJECT_REMOVE, &request)
    }

    /// Starts `workspace.session.create` (WSR-1).
    pub fn session_create(
        &self,
        request: SessionCreateRequest,
    ) -> (CallReceiver<String, WorkspaceError>, DeckTask) {
        self.start::<_, SessionCreateResponse>(METHOD_SESSION_CREATE, &request)
    }

    /// Starts `workspace.session.rename` (WSR-1).
    pub fn session_rename(
        &self,
        request: SessionRenameRequest,
    ) -> (CallReceiver<(), WorkspaceError>, DeckTask) {
        self.start::<_, SessionRenameResponse>(METHOD_SESSION_RENAME, &request)
    }

    /// Starts `workspace.session.kill` (WSR-1).
    pub fn session_kill(
        &self,
        request: SessionKillRequest,
    ) -> (CallReceiver<(), WorkspaceError>, DeckTask) {
        self.start::<_, SessionKillResponse>(METHOD_SESSION_KILL, &request)
    }

    /// Starts `workspace.tab.create` (WSR-1).
    pub fn tab_create(
        &self,
        request: TabCreateRequest,
    ) -> (CallReceiver<String, WorkspaceError>, DeckTask) {
        self.start::<_, TabCreateResponse>(METHOD_TAB_CREATE, &request)
    }

    /// Starts `workspace.tab.rename` (WSR-1).
    pub fn tab_rename(
        &self,
        request: TabRenameRequest,
    ) -> (CallReceiver<(), WorkspaceError>, DeckTask) {
        self.start::<_, TabRenameResponse>(METHOD_TAB_RENAME, &request)
    }

    /// Starts `workspace.tab.close` (WSR-1).
    pub fn tab_close(
        &self,
        request: TabCloseRequest,
    ) -> (CallReceiver<(), WorkspaceError>, DeckTask) {
        self.start::<_, TabCloseResponse>(METHOD_TAB_CLOSE, &request)
    }

    /// Starts `workspace.tab.kill` (WSR-1).
    pub fn tab_kill(
        &self,
        request: TabKillRequest,
    ) -> (CallReceiver<(), WorkspaceError>, DeckTask) {
        self.start::<_, TabKillResponse>(METHOD_TAB_KILL, &request)
    }

    /// Starts `workspace.placement.attach` (WSR-1).
    pub fn placement_attach(
        &self,
        request: PlacementAttachRequest,
    ) -> (CallReceiver<String, WorkspaceError>, DeckTask) {
        self.start::<_, PlacementAttachResponse>(METHOD_PLACEMENT_ATTACH, &request)
    }

    /// Starts `workspace.placement.detach` (WSR-1).
    pub fn placement_detach(
        &self,
        request: PlacementDetachRequest,
    ) -> (CallReceiver<(), WorkspaceError>, DeckTask) {
        self.start::<_, PlacementDetachResponse>(METHOD_PLACEMENT_DETACH, &request)
    }

    /// Starts `instance.create` (IR-3).
    pub fn instance_create(
        &self,
        request: InstanceCreateRequest,
    ) -> (CallReceiver<String, InstanceError>, DeckTask) {
        self.start::<_, InstanceCreateResponse>(METHOD_INSTANCE_CREATE, &request)
    }

    /// Starts `instance.close` (IR-3).
    pub fn instance_close(
        &self,
        request: InstanceCloseRequest,
    ) -> (CallReceiver<(), InstanceError>, DeckTask) {
        self.start::<_, InstanceCloseResponse>(METHOD_INSTANCE_CLOSE, &request)
    }

    fn start<Req, Resp>(
        &self,
        method: &'static str,
        request: &Req,
    ) -> (CallReceiver<Resp::Ok, Resp::Error>, DeckTask)
    where
        Req: Serialize,
        Resp: Flatten + Serialize + DeserializeOwned + Send + 'static,
        Resp::Ok: Send + 'static,
        Resp::Error: Send + 'static,
    {
        start_call::<C, Resp>(
            RpcConn::new(self.rpc.conn().clone()),
            method,
            encode_canonical(request),
        )
    }
}

/// One typed one-shot call: canonical request bytes in, exactly one outcome
/// out. Mirrors the intent plumbing of `task.rs`.
fn start_call<C, Resp>(
    rpc: RpcConn<C>,
    method: &'static str,
    request: Vec<u8>,
) -> (CallReceiver<Resp::Ok, Resp::Error>, DeckTask)
where
    C: ReliableConn + Sync + 'static,
    Resp: Flatten + Serialize + DeserializeOwned + Send + 'static,
    Resp::Ok: Send + 'static,
    Resp::Error: Send + 'static,
{
    let (reply, outcome) = oneshot::channel();
    let task: DeckTask = Box::pin(async move {
        let outcome = match rpc.unary_call_bytes(method, &request).await {
            Ok(bytes) => match decode_canonical::<Resp>(&bytes) {
                Ok(response) => match response.flatten() {
                    Ok(payload) => PlatformOutcome::Ok(payload),
                    Err(error) => PlatformOutcome::Rejected(error),
                },
                Err(_) => PlatformOutcome::Malformed,
            },
            Err(_) => PlatformOutcome::Transport,
        };
        // A dropped receiver means the caller abandoned the call.
        drop(reply.send(outcome));
    });
    (outcome, task)
}
