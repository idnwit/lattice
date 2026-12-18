//! The single-owner workspace core: validation order, atomic application,
//! and delta batches.

use lattice_sync_owner::{MAX_SNAPSHOT_BYTES, StreamSpec};
use lattice_sync_state::{Batch, DeltaOp, Node, Op, Registry, encode_node, validate_tree};
use lattice_workspace::{InstanceId, WORKSPACE_STREAM, workspace_registry_v1};

use crate::call::{WorkspaceAnswer, WorkspaceCall};
use crate::model::Model;
use crate::observed::Observed;
use crate::plan::{placements_path, position};

/// The `hello` schema version of `/workspace` (WSPC-19).
pub const WORKSPACE_SCHEMA_VERSION: u32 = 1;

/// The outcome of one handled call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handled {
    answer: WorkspaceAnswer,
    detached_instances: Vec<InstanceId>,
}

impl Handled {
    /// The method-specific response to release to the caller.
    pub const fn answer(&self) -> &WorkspaceAnswer {
        &self.answer
    }

    /// The first instance whose last placement the applied action removed,
    /// when any; the caller applies IM-12 to it.
    pub fn last_placement_closed(&self) -> Option<&InstanceId> {
        self.detached_instances.first()
    }

    /// Every instance left with no placement anywhere in `/workspace` by an
    /// applied detach, tab close, or session kill; the caller applies IM-12
    /// to each (WSPC-50).
    pub fn detached_instances(&self) -> &[InstanceId] {
        &self.detached_instances
    }
}

/// One validated change, applied only after its batch commits.
pub(crate) struct Change {
    pub(crate) next: Model,
    pub(crate) batch: Batch,
    /// The id the action allocated, if any.
    pub(crate) created: Option<String>,
    /// Every instance left with no placement anywhere in `/workspace`.
    pub(crate) unplaced: Vec<String>,
}

/// The worker's `/workspace` owner (WSPC-1, WSPC-3): the typed tree, the
/// WSR-9 validation order, and the delta batch of every applied action.
///
/// It owns no stream engine, socket, clock, or randomness. The caller
/// registers [`Self::stream_spec`] with its sync owner and commits each
/// batch there; [`Self::handle`] applies the action only after that commit
/// succeeds (WSR-14). The commit closure also receives the post-action
/// tree so the caller's durable store writes it before publishing the
/// batch (WST-3 of `docs/specs/app_sdk/14-workspace-store.md`).
///
/// Durability lives in the caller: [`Self::from_tree`] loads the stored
/// tree at start (WST-5), and the collision-checked id allocation keeps
/// WSPC-22 across restarts (WST-10).
pub struct WorkspaceOwner {
    model: Model,
    registry: Registry,
    /// Distinguishes the ids of this owner lifetime from any earlier one.
    id_epoch: u64,
    next_id: u64,
}

impl WorkspaceOwner {
    /// An empty workspace (WSPC-18). `id_epoch` prefixes every allocated id,
    /// so pass the stream incarnation: ids of an earlier owner lifetime then
    /// never name a record of this one.
    pub fn new(id_epoch: u64) -> Self {
        Self {
            model: Model::default(),
            registry: workspace_registry_v1(),
            id_epoch,
            next_id: 0,
        }
    }

    /// A workspace owner over the loaded store tree of WST-5, validated by
    /// the caller against the schema-version-1 registry. `None` rejects a
    /// tree the validator would already refuse, so passing a validated
    /// tree never fails.
    ///
    /// `id_epoch` is the fresh incarnation, so newly allocated ids never
    /// collide with the loaded ones; allocation additionally checks the
    /// tree, so even a colliding epoch stays unique (WST-10).
    pub fn from_tree(id_epoch: u64, tree: &Node) -> Option<Self> {
        let model = Model::from_node(tree)?;
        Some(Self {
            model,
            registry: workspace_registry_v1(),
            id_epoch,
            next_id: 0,
        })
    }

    /// The memory-journal registration of `/workspace` at `incarnation`,
    /// with the current tree as the tip-0 state (WSPC-1, WSPC-19, SP-88).
    pub fn stream_spec(&self, incarnation: u64) -> StreamSpec {
        StreamSpec::memory(
            WORKSPACE_STREAM,
            incarnation,
            WORKSPACE_SCHEMA_VERSION,
            self.root(),
            workspace_registry_v1(),
        )
    }

    /// The current schema-version-1 tree.
    pub fn root(&self) -> Node {
        self.model.to_node()
    }

    /// Whether any placement of the current tree attaches `instance`.
    pub fn attaches(&self, instance: &InstanceId) -> bool {
        self.model.attaches(instance.as_str())
    }

    /// Whether any session in `/workspace` currently references `project`
    /// (PJ-53, PJR-15).
    pub fn has_session_for_project(&self, project: &str) -> bool {
        self.model.has_project_session(project)
    }

    /// Validates `call` against `observed` in WSR-9 order and, when it
    /// passes, commits its batch through `commit` and applies it. The
    /// closure receives the batch and the post-action tree: a durable
    /// caller writes the tree to its store first, so a failed write
    /// surfaces as the commit error and leaves everything unchanged
    /// (WST-3, WST-4).
    ///
    /// A rejection commits nothing and returns its `WorkspaceError` answer.
    ///
    /// # Errors
    ///
    /// The error of `commit`; the workspace is then unchanged and the caller
    /// resets the call (RPC-19).
    pub fn handle<E>(
        &mut self,
        call: &WorkspaceCall,
        observed: &Observed<'_>,
        commit: impl FnOnce(&Batch, &Node) -> Result<(), E>,
    ) -> Result<Handled, E> {
        let change = match self.plan(call, observed) {
            Ok(change) => change,
            Err(error) => {
                return Ok(Handled {
                    answer: call.answer(Err(error)),
                    detached_instances: Vec::new(),
                });
            }
        };
        commit(&change.batch, &change.next.to_node())?;
        self.model = change.next;
        if change.created.is_some() {
            self.next_id = self.next_id.saturating_add(1);
        }
        let detached_instances = change
            .unplaced
            .iter()
            .filter_map(|id| InstanceId::new(id))
            .collect();
        Ok(Handled {
            answer: call.answer(Ok(change.created.unwrap_or_default())),
            detached_instances,
        })
    }

    /// Removes every placement referencing `instance` in one delta batch,
    /// committing through `commit` only when at least one placement was
    /// removed (WSPC-43, WSPC-44).
    ///
    /// # Errors
    ///
    /// The error of `commit`; the workspace is then unchanged.
    pub fn remove_placements<E>(
        &mut self,
        instance: &InstanceId,
        commit: impl FnOnce(&Batch, &Node) -> Result<(), E>,
    ) -> Result<bool, E> {
        let Some((batch, next)) = self.plan_placement_removal(instance.as_str()) else {
            return Ok(false);
        };
        let next_node = next.to_node();
        commit(&batch, &next_node)?;
        self.model = next;
        Ok(true)
    }

    fn plan_placement_removal(&self, instance: &str) -> Option<(Batch, Model)> {
        let mut ops = Vec::new();
        let mut next = self.model.clone();
        for (s_idx, session) in self.model.sessions.iter().enumerate() {
            for (t_idx, tab) in session.tabs.iter().enumerate() {
                plan_tab_removal(s_idx, t_idx, tab, instance, &mut next, &mut ops)?;
            }
        }
        if ops.is_empty() {
            return None;
        }
        Some((Batch::new(ops), next))
    }

    /// A core over `model`, for tests that need a large tree quickly.
    #[cfg(test)]
    pub(crate) fn seeded(id_epoch: u64, model: Model) -> Self {
        Self {
            model,
            ..Self::new(id_epoch)
        }
    }

    pub(crate) const fn model(&self) -> &Model {
        &self.model
    }

    /// Whether `next` stays within every workspace and tree bound and its
    /// snapshot fits one frame (WSPC-27, SP-29).
    pub(crate) fn within_bounds(&self, next: &Model) -> bool {
        let node = next.to_node();
        validate_tree(&node, &self.registry).is_ok()
            && encode_node(&node).len() <= MAX_SNAPSHOT_BYTES
    }

    /// The next id of `kind`, unique within this owner lifetime and
    /// against every id the loaded store tree already holds (WSPC-6,
    /// WST-10): a candidate naming a present record of its kind is skipped.
    pub(crate) fn next_id(&self, kind: char) -> String {
        let mut candidate = self.next_id;
        loop {
            let id = format!("{kind}-{:016x}-{:x}", self.id_epoch, candidate);
            if !self.id_in_use(kind, &id) {
                return id;
            }
            candidate = candidate.saturating_add(1);
        }
    }

    /// Whether `id` names a record of `kind` in the current tree.
    fn id_in_use(&self, kind: char, id: &str) -> bool {
        match kind {
            's' => self.model.session(id).is_some(),
            't' => self.model.tab(id).is_some(),
            'p' => self.model.placement(id).is_some(),
            _ => false,
        }
    }
}

fn plan_tab_removal(
    s_idx: usize,
    t_idx: usize,
    tab: &crate::model::Tab,
    instance: &str,
    next: &mut Model,
    ops: &mut Vec<DeltaOp>,
) -> Option<()> {
    let indices: Vec<usize> = tab
        .placements
        .iter()
        .enumerate()
        .filter(|(_, placement)| placement.instance == instance)
        .map(|(index, _)| index)
        .collect();
    if indices.is_empty() {
        return Some(());
    }
    let path = placements_path((s_idx, t_idx)).ok()?;
    for index in indices.iter().rev() {
        let idx = position(*index).ok()?;
        ops.push(DeltaOp::new(path.clone(), Op::ListRemove { idx }));
    }
    next.sessions
        .get_mut(s_idx)?
        .tabs
        .get_mut(t_idx)?
        .placements
        .retain(|placement| placement.instance != instance);
    Some(())
}
