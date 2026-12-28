//! The deck session borrower: platform replicas and attached instances of
//! one worker connection, lent the deck-wide model and viewer sources.

mod attach;
mod create;
mod input;
mod new;
mod platform;
mod rebind;

use std::collections::BTreeMap;
use std::task::{Context, Poll};

use lattice_app_package::PackageId;
use lattice_deck_model::{DeckModel, DeckModelError, InputRoute, ShellInput, WorkerId};
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_sync_state::Node;
use lattice_wasm_runtime::RenderEnv;
use lattice_workspace::InstanceId;

use self::create::Creates;
use crate::directory::Entry;
use crate::error::{InputOutcome, SessionInputError};
use crate::jobs::Jobs;
use crate::slot::InstanceSlot;
use crate::stream::StreamSlot;
use crate::task::{DeckTask, call_query, open_link};
use crate::viewers::{SendViewerFactory, ViewerPackages};

use lattice_app_package::Package;

use self::platform::state_replica;

pub use create::{
    CreateError, CreateFailure, CreateId, CreatePhase, CreateRequest, CreateStartError,
    CreateState, CreateTarget, MAX_ACTIVE_CREATES, MAX_TERMINAL_CREATES,
};

/// Deck binding of one worker connection.
///
/// One UI-thread owner holds the session and the deck-wide [`DeckModel`] and
/// [`ViewerPackages`] it borrows: the session never owns them, so the host
/// keeps both across connections and across simultaneous workers.
/// The owner pumps after [`Self::ready`] resolves or after input, and runs
/// every [`DeckTask`] from [`Self::take_tasks`] on the executor of its
/// choice. Shown app content is only ever confirmed replica state; intents
/// never update it optimistically.
pub struct DeckSession<C> {
    rpc: RpcConn<C>,
    worker: WorkerId,
    /// Embedded package ids captured at construction, for the `pkg.inventory`
    /// offers of this connection and every rebind (PP-12, PP-58).
    embedded: Vec<PackageId>,
    /// Viewer package fetches of this connection (PP-66..69, PP-77).
    fetches: Jobs<(Package, usize)>,
    /// Viewer compiles of this connection, off the owner (PP-76).
    compiles: Jobs<SendViewerFactory>,
    directory: StreamSlot,
    /// `/workspace` subscription, absent only in the transitional manual
    /// fixture constructor.
    workspace: Option<StreamSlot>,
    /// `/projects` subscription, absent only in the transitional manual
    /// fixture constructor.
    projects: Option<StreamSlot>,
    /// Records of the last ingested directory snapshot.
    records: BTreeMap<InstanceId, Entry>,
    /// The directory or workspace moved since attachments were last reconciled.
    attachments_stale: bool,
    /// Chrome input may have changed `RenderEnv`; the next pump re-renders.
    env_stale: bool,
    instances: BTreeMap<InstanceId, InstanceSlot>,
    /// Active and finished creation sequences of this session (AP-12).
    pub(super) creates: Creates,
    tasks: Vec<DeckTask>,
}

impl<C> DeckSession<C> {
    /// The worker this session is bound to.
    pub const fn worker(&self) -> &WorkerId {
        &self.worker
    }

    /// Ingests one `/workspace` snapshot into the model.
    ///
    /// # Errors
    ///
    /// The model's snapshot validation error.
    ///
    /// Viewer attachments follow the new placements at the next pump.
    pub fn ingest_workspace(
        &mut self,
        model: &mut DeckModel,
        root: &Node,
    ) -> Result<(), DeckModelError> {
        model.ingest_workspace(&self.worker, root)?;
        self.attachments_stale = true;
        Ok(())
    }

    /// Hands every attached viewer the overrides now in `viewers`, without
    /// recreating it (ST-48). The next [`Self::pump`] renders the change.
    pub fn settings_changed(&mut self, viewers: &ViewerPackages) {
        for slot in self.instances.values_mut() {
            slot.apply_settings(viewers);
        }
        self.env_stale = true;
    }

    /// Whether an instance currently has a viewer attachment.
    pub fn is_attached(&self, iid: &InstanceId) -> bool {
        self.instances.contains_key(iid)
    }

    /// Takes the driver futures produced since the last call.
    ///
    /// These include platform stream channels and recoveries, the package
    /// offer, attachment sync channels, and per-instance calls.
    pub fn take_tasks(&mut self) -> Vec<DeckTask> {
        std::mem::take(&mut self.tasks)
    }
}

impl<C> DeckSession<C>
where
    C: ReliableConn + Clone + Sync + 'static,
{
    /// Routes one shell input; viewer input becomes queued intents.
    ///
    /// Chrome input such as a focus change wakes [`Self::ready`], because its
    /// re-render (FC-10) happens in the next [`Self::pump`].
    ///
    /// # Errors
    ///
    /// A routing or viewer refusal, also recorded as the instance's notice.
    pub fn input(
        &mut self,
        model: &mut DeckModel,
        input: ShellInput,
    ) -> Result<InputOutcome, SessionInputError> {
        match model
            .route_input_for(&self.worker, input)
            .map_err(SessionInputError::Route)?
        {
            InputRoute::Chrome(_) => {
                self.env_stale = true;
                Ok(InputOutcome::Chrome)
            }
            InputRoute::Viewer { instance, bytes } => self.deliver(model, &instance, &bytes),
        }
    }

    /// Applies every available sync frame and call outcome; never blocks.
    ///
    /// Returns whether the shell frame may have changed.
    pub fn pump(&mut self, model: &mut DeckModel, viewers: &mut ViewerPackages) -> bool {
        self.env_stale = false;
        pump_platform_slot(&mut self.directory, &self.rpc, &mut self.tasks);
        if let Some(workspace) = self.workspace.as_mut() {
            pump_platform_slot(workspace, &self.rpc, &mut self.tasks);
        }
        if let Some(projects) = self.projects.as_mut() {
            pump_platform_slot(projects, &self.rpc, &mut self.tasks);
        }
        let mut changed = self.sync_directory(model);
        changed |= self.sync_workspace(model);
        changed |= self.sync_projects(model);
        changed |= self.finish_jobs(viewers);
        self.pump_creates(model);
        if std::mem::take(&mut self.attachments_stale) {
            self.reconcile_attachments(model, viewers);
        }
        self.start_jobs(viewers);
        self.resubscribe_closed();
        for (iid, slot) in &mut self.instances {
            slot.pump_replica();
            slot.discard_stale_query();
            slot.deliver_finished_query();
            let env = render_env(model, &self.worker, iid);
            changed |= slot.render_into(model, &self.worker, iid, env);
            if slot.bridge.app_id() == "dev.lattice.stats"
                && let Some(node) = slot.bridge.replica().state()
            {
                changed |=
                    model.set_worker_telemetry(&self.worker, crate::telemetry::from_state(node));
            }
            changed |= finish_intents(slot, model, &self.worker, iid);
            if !slot.has_query_in_flight()
                && let Some(query) = slot.bridge.take_pending_query()
            {
                let method = format!("app.{}.{}.{}", slot.bridge.app_id(), iid, query.method());
                let generation = slot.bridge.viewer_generation();
                let (reply, task) = call_query(
                    RpcConn::new(self.rpc.conn().clone()),
                    method,
                    query.payload().to_vec(),
                );
                slot.start_query(query.method().to_owned(), generation, reply);
                self.tasks.push(task);
            }
        }
        changed
    }

    /// Resolves when [`Self::pump`] or [`Self::take_tasks`] has work.
    ///
    /// Cancel-safe: every wakeup source keeps its state in the session.
    pub async fn ready(&mut self) {
        std::future::poll_fn(|cx| self.poll_ready(cx)).await;
    }

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        // Poll every source so each registers the waker before sleeping.
        let mut ready = self.directory.poll_ready(cx).is_ready();
        if let Some(workspace) = self.workspace.as_mut() {
            ready |= workspace.poll_ready(cx).is_ready();
        }
        if let Some(projects) = self.projects.as_mut() {
            ready |= projects.poll_ready(cx).is_ready();
        }
        ready |= self.fetches.poll_ready(cx).is_ready();
        ready |= self.compiles.poll_ready(cx).is_ready();
        ready |= self.creates_ready(cx);
        for slot in self.instances.values_mut() {
            ready |= slot.poll_ready(cx).is_ready();
        }
        if ready || self.attachments_stale || self.env_stale || !self.tasks.is_empty() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }

    /// Attaches or detaches viewers so exactly the instances the model needs
    /// a viewer for keep one (ID-14..17).
    fn reconcile_attachments(&mut self, model: &mut DeckModel, viewers: &mut ViewerPackages) {
        // WS-47: leaving `/instances` drops the bridge, link, and queue; so
        // does losing the last reason for a viewer (ID-17).
        let detached: Vec<InstanceId> = self
            .instances
            .keys()
            .filter(|iid| !model.needs_viewer(&self.worker, iid))
            .cloned()
            .collect();
        for iid in detached {
            self.instances.remove(&iid);
            // Nothing a detached viewer rendered stays on screen.
            model.detach_viewer(&self.worker, &iid);
        }
        let records: Vec<(InstanceId, Entry)> = self
            .records
            .iter()
            .filter(|(iid, _)| model.needs_viewer(&self.worker, iid))
            .map(|(iid, entry)| (iid.clone(), entry.clone()))
            .collect();
        for (iid, entry) in records {
            match self.instances.get_mut(&iid) {
                None if entry.live => self.attach(model, viewers, iid, &entry),
                None => {}
                Some(slot) => {
                    let revived = entry.live && !slot.live;
                    slot.live = entry.live;
                    if revived {
                        // WH-20: becoming live again refreshes the subscription.
                        slot.reset_resubscribes();
                        self.resubscribe(&iid);
                    }
                }
            }
        }
    }

    /// Replaces closed state links of live instances (WH-30).
    fn resubscribe_closed(&mut self) {
        let closed: Vec<InstanceId> = self
            .instances
            .iter_mut()
            .filter_map(|(iid, slot)| slot.needs_resubscribe().then(|| iid.clone()))
            .collect();
        for iid in closed {
            self.resubscribe(&iid);
        }
    }

    /// Subscribes again on the current connection. The retained replica
    /// resumes from its watermark (RC-8), so its confirmed state keeps
    /// serving input; only a terminally failed one is replaced (SP-115).
    fn resubscribe(&mut self, iid: &InstanceId) {
        let Some(slot) = self.instances.get_mut(iid) else {
            return;
        };
        let fresh = if slot.bridge.replica().is_failed() {
            let Some(replica) = state_replica(iid, slot.schema) else {
                return;
            };
            Some(replica)
        } else {
            None
        };
        let (link, task) = open_link(RpcConn::new(self.rpc.conn().clone()));
        self.tasks.push(task);
        slot.resubscribe(fresh, link);
    }
}

/// Pumps one platform stream and replaces a terminally failed replica with
/// a fresh subscription on a fresh channel (SP-115). The recovery itself is
/// bounded inside the slot; a later connection rebuild resets that budget.
fn pump_platform_slot<C>(slot: &mut StreamSlot, rpc: &RpcConn<C>, tasks: &mut Vec<DeckTask>)
where
    C: ReliableConn + Clone + Sync + 'static,
{
    slot.pump();
    slot.note_live();
    if slot.needs_recovery() {
        let (link, task) = open_link(RpcConn::new(rpc.conn().clone()));
        slot.recover_failed(link);
        tasks.push(task);
    }
}

/// The `RenderEnv` of one attached instance (FC-9): computed on the deck from
/// the directory record and the worker's focus context, never fetched.
fn render_env(model: &DeckModel, worker: &WorkerId, iid: &InstanceId) -> RenderEnv {
    let scope = model.render_scope(worker, iid).unwrap_or_default();
    let spell = |id: Option<&InstanceId>| id.map(|id| id.as_str().to_owned());
    RenderEnv {
        instance: iid.as_str().to_owned(),
        project: spell(scope.project()),
        focused_instance: spell(scope.focused_instance()),
        focused_project: spell(scope.focused_project()),
    }
}

/// Reports finished intents: failures become notices, `ok` changes nothing
/// shown because state arrives only through the replica (WH-45, FB-26).
fn finish_intents(
    slot: &mut InstanceSlot,
    model: &mut DeckModel,
    worker: &WorkerId,
    iid: &InstanceId,
) -> bool {
    let mut changed = false;
    while let Some((label, outcome)) = slot.queue.take_finished() {
        if let Some(code) = outcome.failure_code() {
            changed |= model.record_refusal(worker, iid, code, &label).is_ok();
        }
    }
    changed
}
