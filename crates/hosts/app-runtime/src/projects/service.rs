//! The worker `/projects` stream and its `project.*` methods
//! (`docs/specs/app_sdk/14-project.md`, `14-project-rpc.md`).

use std::num::NonZeroU64;

use bytes::Bytes;
use lattice_app_host::{AppHost, AppHostError, ProjectId};
use lattice_app_service::Entropy;
use lattice_reliable_contract::ReliableSendStream;
use lattice_rpc::{MethodRouter, RpcError};
use lattice_sync_owner::StreamSpec;
use lattice_workspace::{
    METHOD_PROJECT_CREATE, METHOD_PROJECT_REMOVE, METHOD_PROJECT_RENAME, PRJ_MAX_NAME_BYTES,
    PROJECTS_STREAM, ProjectCreateRequest, ProjectCreateResponse, ProjectError,
    ProjectRemoveRequest, ProjectRenameRequest, ProjectRenameResponse, decode_canonical,
    encode_canonical, projects_registry_v1,
};
use tokio::sync::{mpsc, oneshot};

use crate::workspace::Workspace;

use super::create::{FolderProbe, precheck};
use super::roots::ProjectRoots;
use super::store::ProjectStore;

/// Capacity of the project call queue from RPC handlers to the owner.
///
/// Worker-local backpressure bound, not a wire constant: a full queue makes
/// further handlers await space. One pump answers at most this many calls.
const PROJECT_RPC_QUEUE_LEN: usize = 16;

/// `hello` schema version of `/projects` (PJ-12).
const PROJECTS_SCHEMA_VERSION: u32 = 1;

/// One `project.*` call waiting for the owner's atomic step (PJR-10, PJR-15).
enum ProjectCall {
    Create { name: String, canonical: String },
    Rename { project: String, name: String },
    Remove { project: String },
}

struct ProjectRequest {
    call: ProjectCall,
    reply: oneshot::Sender<Option<Bytes>>,
}

/// Work performed by one [`Projects::pump`].
#[derive(Debug, Default)]
pub(crate) struct ProjectPump {
    /// Calls answered or reset.
    pub(crate) calls: usize,
    /// Ids of the projects the pump created, for the reconciliation
    /// trigger of PJ-33.
    pub(crate) created: Vec<ProjectId>,
    /// Ids of the projects the pump removed, for the reconciliation
    /// trigger of PJ-52.
    pub(crate) removed: Vec<ProjectId>,
}

/// The outcome of one atomic step.
pub(super) enum Applied {
    /// Answered with encoded response bytes (ok or application rejection).
    Answered(Bytes),
    /// The project was created; carries its id and the ok response bytes.
    Created(ProjectId, Bytes),
    /// The project was removed; carries its id and the ok response bytes.
    Removed(ProjectId, Bytes),
    /// The action failed past validation; the caller resets (RPC-19).
    Reset,
}

/// The `/projects` owner bound to its RPC methods: the durable store it
/// writes before every delta (PJ-38, PJ-39), the worker roots row 6 of
/// PJR-9 is confined to, the bounded call queue, and the one call `ready`
/// took off it.
pub(crate) struct Projects {
    probe: FolderProbe,
    pub(super) store: ProjectStore,
    pub(super) roots: ProjectRoots,
    calls: mpsc::Receiver<ProjectRequest>,
    sender: mpsc::Sender<ProjectRequest>,
    pending: Option<ProjectRequest>,
}

impl Projects {
    /// Registers `/projects` on `host` at `incarnation`, its state the
    /// loaded store, so every replica starts from a snapshot (PJ-41,
    /// SP-123).
    pub(crate) fn new(
        host: &mut AppHost,
        store: ProjectStore,
        incarnation: NonZeroU64,
        probe: FolderProbe,
        roots: ProjectRoots,
    ) -> Result<Self, AppHostError> {
        host.register_platform_stream(StreamSpec::memory(
            PROJECTS_STREAM,
            incarnation.get(),
            PROJECTS_SCHEMA_VERSION,
            store.tree().clone(),
            projects_registry_v1(),
        ))?;
        let (sender, calls) = mpsc::channel(PROJECT_RPC_QUEUE_LEN);
        Ok(Self {
            probe,
            store,
            roots,
            calls,
            sender,
            pending: None,
        })
    }

    /// Registers `project.create`, `project.rename`, and `project.remove` on
    /// `router`. Non-canonical requests reset (PJR-6); per-call prechecks
    /// run in each call's handler (PJR-12, PJR-14).
    pub(crate) fn register<T>(&self, router: &mut MethodRouter<T>)
    where
        T: ReliableSendStream + 'static,
    {
        let create_sender = self.sender.clone();
        let probe = self.probe.clone();
        router.register_unary(METHOD_PROJECT_CREATE, move |payload: Bytes| {
            handle_create(
                create_sender.clone(),
                probe.clone(),
                decode_canonical(&payload).ok(),
            )
        });
        let rename_sender = self.sender.clone();
        router.register_unary(METHOD_PROJECT_RENAME, move |payload: Bytes| {
            handle_rename(rename_sender.clone(), decode_canonical(&payload).ok())
        });
        let remove_sender = self.sender.clone();
        router.register_unary(METHOD_PROJECT_REMOVE, move |payload: Bytes| {
            handle_remove(remove_sender.clone(), decode_canonical(&payload).ok())
        });
    }

    /// Resolves when a call waits. Cancel-safe.
    pub(crate) async fn ready(&mut self) {
        if self.pending.is_none() {
            // `self` holds a sender, so the queue never reports closed.
            self.pending = self.calls.recv().await;
        }
    }

    /// Answers up to [`PROJECT_RPC_QUEUE_LEN`] queued calls, one atomic
    /// step each (PJR-10, PJR-15), checking `workspace` for session
    /// references during `project.remove` and writing the store (PJ-38)
    /// before committing `/projects` deltas (PJ-39).
    pub(crate) fn pump(
        &mut self,
        host: &mut AppHost,
        workspace: &Workspace,
        entropy: &mut Entropy,
    ) -> ProjectPump {
        let mut pump = ProjectPump::default();
        while pump.calls < PROJECT_RPC_QUEUE_LEN {
            let Some(request) = self.pending.take().or_else(|| self.calls.try_recv().ok()) else {
                break;
            };
            let outcome = match &request.call {
                ProjectCall::Create { name, canonical } => {
                    self.apply_create(host, entropy, name, canonical)
                }
                ProjectCall::Rename { project, name } => self.apply_rename(host, project, name),
                ProjectCall::Remove { project } => self.apply_remove(host, workspace, project),
            };
            match outcome {
                Applied::Answered(bytes) => drop(request.reply.send(Some(bytes))),
                Applied::Created(id, bytes) => {
                    pump.created.push(id);
                    drop(request.reply.send(Some(bytes)));
                }
                Applied::Removed(id, bytes) => {
                    pump.removed.push(id);
                    drop(request.reply.send(Some(bytes)));
                }
                // A dropped receiver means the caller cancelled.
                Applied::Reset => drop(request.reply.send(None)),
            }
            pump.calls += 1;
        }
        pump
    }
}

async fn handle_create(
    sender: mpsc::Sender<ProjectRequest>,
    probe: FolderProbe,
    request: Option<ProjectCreateRequest>,
) -> Result<Bytes, RpcError> {
    let reset = || RpcError::UnknownMethod(METHOD_PROJECT_CREATE.to_owned());
    let request = request.ok_or_else(reset)?;
    let canonical = match precheck(&request, &probe).await {
        Ok(canonical) => canonical,
        Err(error) => {
            return Ok(Bytes::from(encode_canonical(
                &ProjectCreateResponse::Error(error),
            )));
        }
    };
    forward_call(
        sender,
        METHOD_PROJECT_CREATE,
        ProjectCall::Create {
            name: request.name,
            canonical,
        },
    )
    .await
}

async fn handle_rename(
    sender: mpsc::Sender<ProjectRequest>,
    request: Option<ProjectRenameRequest>,
) -> Result<Bytes, RpcError> {
    let reset = || RpcError::UnknownMethod(METHOD_PROJECT_RENAME.to_owned());
    let request = request.ok_or_else(reset)?;
    if request.name.len() > PRJ_MAX_NAME_BYTES {
        let response = ProjectRenameResponse::Error(ProjectError::BoundsExceeded);
        return Ok(Bytes::from(encode_canonical(&response)));
    }
    forward_call(
        sender,
        METHOD_PROJECT_RENAME,
        ProjectCall::Rename {
            project: request.project,
            name: request.name,
        },
    )
    .await
}

async fn handle_remove(
    sender: mpsc::Sender<ProjectRequest>,
    request: Option<ProjectRemoveRequest>,
) -> Result<Bytes, RpcError> {
    let reset = || RpcError::UnknownMethod(METHOD_PROJECT_REMOVE.to_owned());
    let request = request.ok_or_else(reset)?;
    forward_call(
        sender,
        METHOD_PROJECT_REMOVE,
        ProjectCall::Remove {
            project: request.project,
        },
    )
    .await
}

async fn forward_call(
    sender: mpsc::Sender<ProjectRequest>,
    method: &'static str,
    call: ProjectCall,
) -> Result<Bytes, RpcError> {
    let reset = || RpcError::UnknownMethod(method.to_owned());
    let (reply, response) = oneshot::channel();
    sender
        .send(ProjectRequest { call, reply })
        .await
        .map_err(|_| reset())?;
    response.await.ok().flatten().ok_or_else(reset)
}
