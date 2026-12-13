//! The worker `/projects` stream and its `project.create` method
//! (`docs/specs/app_sdk/14-project.md`, `14-project-rpc.md`).

use std::num::NonZeroU64;

use bytes::Bytes;
use lattice_app_host::{AppHost, AppHostError};
use lattice_reliable_contract::ReliableSendStream;
use lattice_rpc::{MethodRouter, RpcError};
use lattice_sync_owner::StreamSpec;
use lattice_workspace::{
    METHOD_PROJECT_CREATE, PROJECTS_STREAM, ProjectCreateRequest, ProjectCreateResponse,
    decode_canonical, encode_canonical, projects_registry_v1,
};
use tokio::sync::{mpsc, oneshot};

use super::create::first_failure;
use super::store::ProjectStore;

/// Capacity of the project call queue from RPC handlers to the owner.
///
/// Worker-local backpressure bound, not a wire constant: a full queue makes
/// further handlers await space. One pump answers at most this many calls.
const PROJECT_RPC_QUEUE_LEN: usize = 16;

/// `hello` schema version of `/projects` (PJ-12).
const PROJECTS_SCHEMA_VERSION: u32 = 1;

/// One decoded `project.create` waiting for the owner.
struct ProjectRequest {
    request: ProjectCreateRequest,
    reply: oneshot::Sender<Bytes>,
}

/// The `/projects` owner bound to its RPC method: the bounded call queue
/// and the one call `ready` took off it.
pub(crate) struct Projects {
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
        store: &ProjectStore,
        incarnation: NonZeroU64,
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
            calls,
            sender,
            pending: None,
        })
    }

    /// Registers `project.create` on `router`. A request that is not
    /// canonical postcard resets before it reaches the owner (PJR-6).
    pub(crate) fn register<T>(&self, router: &mut MethodRouter<T>)
    where
        T: ReliableSendStream + 'static,
    {
        let sender = self.sender.clone();
        router.register_unary(METHOD_PROJECT_CREATE, move |payload: Bytes| {
            forward(sender.clone(), decode_canonical(&payload).ok())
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
    /// step each (PJR-10); returns how many it answered. No call changes
    /// the store yet: see [`first_failure`].
    pub(crate) fn pump(&mut self) -> usize {
        let mut answered = 0;
        while answered < PROJECT_RPC_QUEUE_LEN {
            let Some(call) = self.pending.take().or_else(|| self.calls.try_recv().ok()) else {
                break;
            };
            let response = ProjectCreateResponse::Error(first_failure(&call.request));
            // A dropped receiver means the caller cancelled.
            drop(call.reply.send(Bytes::from(encode_canonical(&response))));
            answered += 1;
        }
        answered
    }
}

/// Hands one decoded call to the owner and awaits its answer; a request
/// that failed decoding resets the call (PJR-6).
async fn forward(
    sender: mpsc::Sender<ProjectRequest>,
    request: Option<ProjectCreateRequest>,
) -> Result<Bytes, RpcError> {
    let reset = || RpcError::UnknownMethod(METHOD_PROJECT_CREATE.to_owned());
    let request = request.ok_or_else(reset)?;
    let (reply, response) = oneshot::channel();
    sender
        .send(ProjectRequest { request, reply })
        .await
        .map_err(|_| reset())?;
    response.await.map_err(|_| reset())
}
