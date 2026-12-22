//! The worker `/workspace` stream and its `workspace.*` methods
//! (`docs/specs/app_sdk/14-workspace.md`, `14-workspace-rpc.md`).

use std::collections::BTreeSet;
use std::num::NonZeroU64;

use bytes::Bytes;
use lattice_app_host::{AppHost, AppHostError, PaneCloseMode, ProjectId};
use lattice_reliable_contract::ReliableSendStream;
use lattice_rpc::{MethodRouter, RpcError};
use lattice_sync_state::Node;
use lattice_workspace::{INSTANCES_STREAM, WORKSPACE_STREAM};
use lattice_workspace_owner::{Observed, WORKSPACE_METHODS, WorkspaceCall, WorkspaceOwner};
use tokio::sync::{mpsc, oneshot};

use crate::workspace_store::WorkspaceStore;

/// Result of one placement pruning attempt (WSPC-43).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PruneOutcome {
    /// Placements were removed and committed.
    Removed,
    /// No placement referenced the instance.
    Absent,
    /// The durable write or stream commit failed; retry later.
    Failed,
}

/// Capacity of the workspace call queue from RPC handlers to the owner.
///
/// Worker-local backpressure bound, not a wire constant: a full queue makes
/// further handlers await space (`send().await`). One pump answers at most
/// this many calls.
pub(crate) const WORKSPACE_RPC_QUEUE_LEN: usize = 16;

/// One decoded workspace call waiting for the owner.
struct WorkspaceRequest {
    call: WorkspaceCall,
    /// Canonical response bytes, or `None` to reset the call.
    reply: oneshot::Sender<Option<Bytes>>,
}

/// Answers whose commits are applied but not yet routed to sync channels.
pub(crate) struct Settled(Vec<(oneshot::Sender<Option<Bytes>>, Option<Bytes>)>);

impl Settled {
    /// Releases every answer; returns how many calls were answered or reset.
    pub(crate) fn release(self) -> usize {
        let count = self.0.len();
        for (reply, response) in self.0 {
            // A dropped receiver means the caller cancelled; the applied
            // action stands (WSR-19, WSR-20).
            drop(reply.send(response));
        }
        count
    }
}

/// The worker `/workspace` owner bound to its RPC methods: the core, the
/// durable store written before every delta when configured (WST-3), the
/// bounded call queue, and the one call `ready` took off it.
pub(crate) struct Workspace {
    core: WorkspaceOwner,
    store: Option<WorkspaceStore>,
    calls: mpsc::Receiver<WorkspaceRequest>,
    sender: mpsc::Sender<WorkspaceRequest>,
    pending: Option<WorkspaceRequest>,
}

impl Workspace {
    /// An empty workspace registered on `host` at `incarnation`, which also
    /// scopes its ids (WSPC-18, SP-64). No store: the tree is memory-only,
    /// for tests that do not exercise durability.
    pub(crate) fn new(host: &mut AppHost, incarnation: NonZeroU64) -> Result<Self, AppHostError> {
        Self::build(
            host,
            incarnation,
            WorkspaceOwner::new(incarnation.get()),
            None,
        )
    }

    /// The workspace of the loaded store: `tree` is the stored tree of
    /// WST-5, `None` when the absent store file means an empty workspace
    /// (WST-7), and every later action writes `store` before its delta
    /// publishes (WST-3, WST-9).
    ///
    /// # Errors
    ///
    /// [`crate::RuntimeError::WorkspaceTree`] for a store tree that does
    /// not parse into the workspace model — impossible past
    /// [`crate::WorkspaceStore::load`], which validates it — or the
    /// [`AppHostError`] of the stream registration.
    pub(crate) fn durable(
        host: &mut AppHost,
        incarnation: NonZeroU64,
        store: WorkspaceStore,
        tree: Option<&Node>,
    ) -> Result<Self, crate::error::RuntimeError> {
        let core = match tree {
            Some(tree) => WorkspaceOwner::from_tree(incarnation.get(), tree)
                .ok_or(crate::error::RuntimeError::WorkspaceTree)?,
            None => WorkspaceOwner::new(incarnation.get()),
        };
        Ok(Self::build(host, incarnation, core, Some(store))?)
    }

    fn build(
        host: &mut AppHost,
        incarnation: NonZeroU64,
        core: WorkspaceOwner,
        store: Option<WorkspaceStore>,
    ) -> Result<Self, AppHostError> {
        host.register_platform_stream(core.stream_spec(incarnation.get()))?;
        let (sender, calls) = mpsc::channel(WORKSPACE_RPC_QUEUE_LEN);
        Ok(Self {
            core,
            store,
            calls,
            sender,
            pending: None,
        })
    }

    /// Whether any placement of the workspace attaches `iid`.
    pub(crate) fn attaches(&self, iid: &lattice_workspace::InstanceId) -> bool {
        self.core.attaches(iid)
    }

    /// Whether any `/workspace` session currently references `project`
    /// (PJ-53, PJR-15).
    pub(crate) fn has_session_for_project(&self, project: &ProjectId) -> bool {
        self.core.has_session_for_project(project.as_str())
    }

    /// Removes every placement of `iid` in one durable delta batch
    /// (WSPC-43, WSPC-44).
    pub(crate) fn remove_placements(
        &mut self,
        host: &mut AppHost,
        iid: &lattice_workspace::InstanceId,
    ) -> PruneOutcome {
        let store = self.store.clone();
        match self.core.remove_placements(iid, |batch, next| {
            if let Some(store) = &store {
                store.write(next)?;
            }
            host.commit_platform_stream(WORKSPACE_STREAM, batch)
                .map_err(std::io::Error::other)
        }) {
            Ok(true) => PruneOutcome::Removed,
            Ok(false) => PruneOutcome::Absent,
            Err(_) => PruneOutcome::Failed,
        }
    }

    /// Registers every `workspace.*` method on `router`. A request that is
    /// not canonical postcard resets before it reaches the owner (WSR-16).
    pub(crate) fn register<T>(&self, router: &mut MethodRouter<T>)
    where
        T: ReliableSendStream + 'static,
    {
        for method in WORKSPACE_METHODS {
            let sender = self.sender.clone();
            router.register_unary(method, move |payload: Bytes| {
                forward(
                    sender.clone(),
                    method,
                    WorkspaceCall::decode(method, &payload),
                )
            });
        }
    }

    /// Resolves when a call waits. Cancel-safe.
    pub(crate) async fn ready(&mut self) {
        if self.pending.is_none() {
            // The workspace holds a sender, so the queue never reports closed.
            self.pending = self.calls.recv().await;
        }
    }

    /// Applies up to [`WORKSPACE_RPC_QUEUE_LEN`] queued calls, one atomic
    /// step each (WSR-14), against the `/instances` state and `projects`
    /// seen at that step (WSPC-33, IR-21).
    ///
    /// A detach that leaves an instance with no placement closes it on
    /// `host` (IM-12); the host leaves scoped instances running (IM-22).
    /// Release the returned answers after routing the commits.
    pub(crate) fn pump(&mut self, host: &mut AppHost, projects: &BTreeSet<ProjectId>) -> Settled {
        let mut settled = Vec::new();
        while settled.len() < WORKSPACE_RPC_QUEUE_LEN {
            let Some(request) = self.next_call() else {
                break;
            };
            let response = self.apply(host, projects, &request.call);
            settled.push((request.reply, response));
        }
        Settled(settled)
    }

    /// One call's response bytes, or `None` when its commit failed and the
    /// call resets (RPC-19).
    fn apply(
        &mut self,
        host: &mut AppHost,
        projects: &BTreeSet<ProjectId>,
        call: &WorkspaceCall,
    ) -> Option<Bytes> {
        let directory = host.owner().state(INSTANCES_STREAM).cloned();
        let has_project =
            |id: &str| ProjectId::new(id).is_some_and(|project| projects.contains(&project));
        let observed = Observed::new(directory.as_ref(), &has_project);
        let store = self.store.clone();
        let handled = self
            .core
            .handle(call, &observed, |batch, next| {
                // WST-3, WST-4: the store write comes first, and its
                // failure leaves both the store and `/workspace`
                // unchanged.
                if let Some(store) = &store {
                    store.write(next)?;
                }
                host.commit_platform_stream(WORKSPACE_STREAM, batch)
                    .map_err(std::io::Error::other)
            })
            .ok()?;
        // WSPC-51: only tab.kill ends the unattached instances with a kill.
        let mode = match call {
            WorkspaceCall::TabKill(_) => PaneCloseMode::Kill,
            _ => PaneCloseMode::Close,
        };
        let mut close_failed = false;
        for iid in handled.detached_instances() {
            if host.last_placement_closed_with(iid, mode).is_err() {
                close_failed = true;
            }
        }
        if close_failed {
            // The workspace commit already landed (WSR-19); reset the call
            // so the failed instance close is reported rather than ignored.
            return None;
        }
        Some(Bytes::from(handled.answer().encode()))
    }

    fn next_call(&mut self) -> Option<WorkspaceRequest> {
        self.pending.take().or_else(|| self.calls.try_recv().ok())
    }
}

/// Hands one decoded call to the owner and awaits its answer. Every outcome
/// without response bytes resets the call stream.
async fn forward(
    sender: mpsc::Sender<WorkspaceRequest>,
    method: &'static str,
    call: Option<WorkspaceCall>,
) -> Result<Bytes, RpcError> {
    let reset = || RpcError::UnknownMethod(method.to_owned());
    let call = call.ok_or_else(reset)?;
    let (reply, response) = oneshot::channel();
    sender
        .send(WorkspaceRequest { call, reply })
        .await
        .map_err(|_| reset())?;
    response.await.ok().flatten().ok_or_else(reset)
}
