//! The worker `/projects` stream and its `project.create` method
//! (`docs/specs/app_sdk/14-project.md`, `14-project-rpc.md`).

use std::num::NonZeroU64;

use bytes::Bytes;
use lattice_app_host::{AppHost, AppHostError, ProjectId};
use lattice_app_service::Entropy;
use lattice_reliable_contract::ReliableSendStream;
use lattice_rpc::{MethodRouter, RpcError};
use lattice_sync_owner::StreamSpec;
use lattice_sync_state::{Batch, DeltaOp, Op, Path};
use lattice_workspace::{
    METHOD_PROJECT_CREATE, PRJ_MAX_PROJECTS, PROJECTS_STREAM, ProjectCreateRequest,
    ProjectCreateResponse, ProjectError, decode_canonical, encode_canonical, projects_registry_v1,
};
use tokio::sync::{mpsc, oneshot};

use super::create::{FolderProbe, precheck};
use super::roots::ProjectRoots;
use super::store::{ProjectStore, project_node};

/// Capacity of the project call queue from RPC handlers to the owner.
///
/// Worker-local backpressure bound, not a wire constant: a full queue makes
/// further handlers await space. One pump answers at most this many calls.
const PROJECT_RPC_QUEUE_LEN: usize = 16;

/// `hello` schema version of `/projects` (PJ-12).
const PROJECTS_SCHEMA_VERSION: u32 = 1;

/// Draws of a colliding project id before allocation gives up; a random
/// 128-bit id collides only against the up to 256 stored ones, so a second
/// draw practically never happens.
const MAX_ID_DRAWS: usize = 8;

/// One `project.create` that passed rows 1 to 5, waiting for the owner's
/// atomic step (PJR-10).
struct ProjectRequest {
    /// The display name rows 2 and 8 check.
    name: String,
    /// The canonical folder of row 5.
    canonical: String,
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
}

/// The `/projects` owner bound to its RPC method: the durable store it
/// writes before every delta (PJ-38, PJ-39), the worker roots row 6 of
/// PJR-9 is confined to, the bounded call queue, and the one call `ready`
/// took off it.
pub(crate) struct Projects {
    probe: FolderProbe,
    store: ProjectStore,
    roots: ProjectRoots,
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

    /// Registers `project.create` on `router`. A request that is not
    /// canonical postcard resets (PJR-6); rows 2 to 5 run in the call's own
    /// handler, so a slow folder check holds only that call (PJR-12,
    /// PJR-14).
    pub(crate) fn register<T>(&self, router: &mut MethodRouter<T>)
    where
        T: ReliableSendStream + 'static,
    {
        let sender = self.sender.clone();
        let probe = self.probe.clone();
        router.register_unary(METHOD_PROJECT_CREATE, move |payload: Bytes| {
            handle(
                sender.clone(),
                probe.clone(),
                decode_canonical(&payload).ok(),
            )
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
    /// step each (PJR-10): rows 6 to 8 against the store seen at that
    /// step, then the store write of PJ-38 before the `/projects` commit
    /// of PJ-39.
    pub(crate) fn pump(&mut self, host: &mut AppHost, entropy: &mut Entropy) -> ProjectPump {
        let mut pump = ProjectPump::default();
        while pump.calls < PROJECT_RPC_QUEUE_LEN {
            let Some(call) = self.pending.take().or_else(|| self.calls.try_recv().ok()) else {
                break;
            };
            match self.apply(host, entropy, &call) {
                Applied::Rejected(response) => {
                    drop(
                        call.reply
                            .send(Some(Bytes::from(encode_canonical(&response)))),
                    );
                }
                Applied::Created(id, response) => {
                    pump.created.push(id);
                    drop(
                        call.reply
                            .send(Some(Bytes::from(encode_canonical(&response)))),
                    );
                }
                // A dropped receiver means the caller cancelled.
                Applied::Reset => drop(call.reply.send(None)),
            }
            pump.calls += 1;
        }
        pump
    }

    /// One call's atomic step: rows 6 to 8 of PJR-9 in order, then id
    /// allocation, the `created` ordinal of PJ-45, the store write, and
    /// the stream commit.
    fn apply(
        &mut self,
        host: &mut AppHost,
        entropy: &mut Entropy,
        call: &ProjectRequest,
    ) -> Applied {
        let reject = |error| Applied::Rejected(ProjectCreateResponse::Error(error));
        if !self.roots.allows(&call.canonical) {
            return reject(ProjectError::FolderDenied);
        }
        if self.store.len() >= PRJ_MAX_PROJECTS {
            return reject(ProjectError::BoundsExceeded);
        }
        if self.store.has_name(&call.name) {
            return reject(ProjectError::DuplicateName);
        }
        let Some(id) = allocate_id(entropy, &self.store) else {
            return Applied::Reset;
        };
        let created = self.store.max_created().saturating_add(1);
        #[expect(
            clippy::cast_precision_loss,
            reason = "created is bounded by 2^53 through the whole-tree validation"
        )]
        let node = project_node(call.name.clone(), call.canonical.clone(), created as f64);
        let Ok(candidate) = self
            .store
            .inserted(&id, &call.name, &call.canonical, created)
        else {
            return Applied::Reset;
        };
        // PJ-39, PJ-40: the store write comes first, and its failure
        // leaves both the store and `/projects` unchanged.
        if candidate.write().is_err() {
            return Applied::Reset;
        }
        let batch = Batch::new(vec![DeltaOp::new(
            Path::new(Vec::new()),
            Op::MapSet {
                key: id.as_str().to_owned(),
                node,
            },
        )]);
        if host
            .commit_platform_stream(PROJECTS_STREAM, &batch)
            .is_err()
        {
            return Applied::Reset;
        }
        host.set_project_folder(&id, call.canonical.clone());
        self.store = candidate;
        Applied::Created(
            id.clone(),
            ProjectCreateResponse::Ok(id.as_str().to_owned()),
        )
    }
}

/// The outcome of one atomic step.
enum Applied {
    /// Rows 6 to 8 rejected the call.
    Rejected(ProjectCreateResponse),
    /// The project was created; carries its id and the ok response.
    Created(ProjectId, ProjectCreateResponse),
    /// The action failed past validation; the caller resets (RPC-19).
    Reset,
}

/// Allocates a random 16-byte project id not already in the store
/// (PJ-19, PJ-27); `None` only when the random source fails.
fn allocate_id(entropy: &mut Entropy, store: &ProjectStore) -> Option<ProjectId> {
    for _ in 0..MAX_ID_DRAWS {
        let mut bytes = [0_u8; 16];
        if !entropy(&mut bytes) {
            return None;
        }
        let id = ProjectId::new(&hex_encode(&bytes))?;
        if !store.ids().contains(&id) {
            return Some(id);
        }
    }
    None
}

/// Lowercase hexadecimal encoding of the raw id bytes (ID-25).
fn hex_encode(bytes: &[u8; 16]) -> String {
    let mut out = String::with_capacity(32);
    for byte in bytes {
        out.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        out.push(char::from_digit(u32::from(byte & 0xf), 16).unwrap_or('0'));
    }
    out
}

/// Answers one call: a decode failure resets (PJR-6), a failure of rows 2
/// to 5 answers at once, and a passing call waits for the owner's step.
async fn handle(
    sender: mpsc::Sender<ProjectRequest>,
    probe: FolderProbe,
    request: Option<ProjectCreateRequest>,
) -> Result<Bytes, RpcError> {
    let reset = || RpcError::UnknownMethod(METHOD_PROJECT_CREATE.to_owned());
    let request = request.ok_or_else(reset)?;
    let canonical = match precheck(&request, &probe).await {
        Ok(canonical) => canonical,
        Err(error) => {
            let response = ProjectCreateResponse::Error(error);
            return Ok(Bytes::from(encode_canonical(&response)));
        }
    };
    let (reply, response) = oneshot::channel();
    sender
        .send(ProjectRequest {
            name: request.name,
            canonical,
            reply,
        })
        .await
        .map_err(|_| reset())?;
    response.await.ok().flatten().ok_or_else(reset)
}
