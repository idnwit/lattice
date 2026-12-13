//! The deck session owner: model, directory replica, and attached instances.

mod attach;
mod rebind;

use std::collections::BTreeMap;
use std::task::{Context, Poll};

use lattice_app_package::Package;
use lattice_deck_bridge::InputError;
use lattice_deck_model::{
    DeckModel, DeckModelError, InputRoute, LinkState, ShellFrame, ShellInput, WorkerConfig,
    WorkerId,
};
use lattice_input_events::decode_event;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_sync_replica::{Replica, ReplicaConfig, ResumePoint};
use lattice_sync_state::Node;
use lattice_wasm_runtime::RenderEnv;
use lattice_workspace::{
    INSTANCES_STREAM, InstanceId, instance_state_stream_name, instances_registry_v1,
};

use crate::directory::{Entry, entries};
use crate::error::{InputOutcome, SessionInputError};
use crate::fetch::offer_inventory;
use crate::jobs::Jobs;
use crate::link::LinkSlot;
use crate::queue::{INTENT_QUEUE_FULL, intent_label};
use crate::slot::InstanceSlot;
use crate::task::{DeckTask, call_intent, open_link};
use crate::viewers::{AppSchema, SendViewerFactory, ViewerPackages};

/// Schema version of `/instances` (ID-20).
const DIRECTORY_SCHEMA_VERSION: u32 = 1;

/// Deck binding of one worker connection.
///
/// One UI-thread owner holds the session. It pumps after [`Self::ready`]
/// resolves or after input, and runs every [`DeckTask`] from
/// [`Self::take_tasks`] on the executor of its choice. Shown app content is
/// only ever confirmed replica state; intents never update it optimistically.
pub struct DeckSession<C> {
    rpc: RpcConn<C>,
    worker: WorkerId,
    model: DeckModel,
    viewers: ViewerPackages,
    /// Viewer package fetches of this connection (PP-66..69, PP-77).
    fetches: Jobs<(Package, usize)>,
    /// Viewer compiles of this connection, off the owner (PP-76).
    compiles: Jobs<SendViewerFactory>,
    directory: Replica,
    directory_link: LinkSlot,
    directory_seen: Option<ResumePoint>,
    /// Records of the last ingested directory snapshot.
    records: BTreeMap<InstanceId, Entry>,
    /// The directory or workspace moved since attachments were last reconciled.
    attachments_stale: bool,
    /// Chrome input may have changed `RenderEnv`; the next pump re-renders.
    env_stale: bool,
    instances: BTreeMap<InstanceId, InstanceSlot>,
    tasks: Vec<DeckTask>,
}

impl<C> DeckSession<C> {
    /// The deck's viewer sources, the deck cache included (PP-63).
    pub const fn viewers(&self) -> &ViewerPackages {
        &self.viewers
    }

    /// Ends the session and hands back its viewer sources, so the next
    /// connection reuses every cached package (PP-65).
    pub fn into_viewers(self) -> ViewerPackages {
        self.viewers
    }

    /// Ingests one `/workspace` snapshot into the model.
    ///
    /// # Errors
    ///
    /// The model's snapshot validation error.
    ///
    /// Viewer attachments follow the new placements at the next pump.
    pub fn ingest_workspace(&mut self, root: &Node) -> Result<(), DeckModelError> {
        self.model.ingest_workspace(&self.worker, root)?;
        self.attachments_stale = true;
        Ok(())
    }

    /// Replaces the worker link state shown by the model.
    ///
    /// # Errors
    ///
    /// [`DeckModelError::UnknownWorker`] never occurs for the session worker.
    pub fn set_link(&mut self, link: LinkState) -> Result<(), DeckModelError> {
        self.model.set_link(&self.worker, link)
    }

    /// The owned deck model.
    pub const fn model(&self) -> &DeckModel {
        &self.model
    }

    /// The current shell frame.
    pub fn frame(&self) -> ShellFrame {
        self.model.shell_frame()
    }

    /// Whether an instance currently has a viewer attachment.
    pub fn is_attached(&self, iid: &InstanceId) -> bool {
        self.instances.contains_key(iid)
    }

    /// Takes the driver futures produced since the last call.
    ///
    /// At most one sync channel task per attachment plus one call task per
    /// instance accumulate between calls.
    pub fn take_tasks(&mut self) -> Vec<DeckTask> {
        std::mem::take(&mut self.tasks)
    }
}

impl<C> DeckSession<C>
where
    C: ReliableConn + Clone + Sync + 'static,
{
    /// Creates the session for worker `id`, its `/instances` subscription
    /// task, and the `pkg.inventory` offer of the embedded packages (PP-12);
    /// `title` and `link` are the worker's chrome metadata.
    pub fn new(
        rpc: RpcConn<C>,
        id: WorkerId,
        title: impl Into<String>,
        link: LinkState,
        viewers: ViewerPackages,
    ) -> Self {
        let mut model = DeckModel::default();
        model.upsert_worker(WorkerConfig::new(id.clone(), title, link));
        let (directory_link, task) = open_link(RpcConn::new(rpc.conn().clone()));
        let offer = offer_inventory(RpcConn::new(rpc.conn().clone()), &viewers.embedded());
        Self {
            rpc,
            worker: id,
            model,
            viewers,
            fetches: Jobs::default(),
            compiles: Jobs::default(),
            directory: directory_replica(),
            directory_link,
            directory_seen: None,
            records: BTreeMap::new(),
            attachments_stale: false,
            env_stale: false,
            instances: BTreeMap::new(),
            tasks: vec![task, offer],
        }
    }

    /// Routes one shell input; viewer input becomes queued intents.
    ///
    /// Chrome input such as a focus change wakes [`Self::ready`], because its
    /// re-render (FC-10) happens in the next [`Self::pump`].
    ///
    /// # Errors
    ///
    /// A routing or viewer refusal, also recorded as the instance's notice.
    pub fn input(&mut self, input: ShellInput) -> Result<InputOutcome, SessionInputError> {
        match self
            .model
            .route_input(input)
            .map_err(SessionInputError::Route)?
        {
            InputRoute::Chrome(_) => {
                self.env_stale = true;
                Ok(InputOutcome::Chrome)
            }
            InputRoute::Viewer { instance, bytes } => self.deliver(&instance, &bytes),
        }
    }

    /// Applies every available sync frame and call outcome; never blocks.
    ///
    /// Returns whether the shell frame may have changed.
    pub fn pump(&mut self) -> bool {
        self.env_stale = false;
        self.directory_link
            .pump_with(&mut self.directory, Replica::handle, Replica::poll_output);
        let mut changed = self.sync_directory();
        changed |= self.finish_jobs();
        if std::mem::take(&mut self.attachments_stale) {
            self.reconcile_attachments();
        }
        self.start_jobs();
        self.resubscribe_closed();
        for (iid, slot) in &mut self.instances {
            slot.pump_replica();
            let env = render_env(&self.model, &self.worker, iid);
            changed |= slot.render_into(&mut self.model, &self.worker, iid, env);
            changed |= finish_call(slot, &mut self.model, &self.worker, iid);
            if let Some(intent) = slot.queue.next_to_send() {
                let (reply, task) = call_intent(RpcConn::new(self.rpc.conn().clone()), &intent);
                slot.queue.start(intent_label(&intent), reply);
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
        let mut ready = self.directory_link.poll_ready(cx).is_ready();
        ready |= self.fetches.poll_ready(cx).is_ready();
        ready |= self.compiles.poll_ready(cx).is_ready();
        for slot in self.instances.values_mut() {
            ready |= slot.poll_ready(cx).is_ready();
        }
        if ready || self.attachments_stale || self.env_stale || !self.tasks.is_empty() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }

    fn deliver(
        &mut self,
        iid: &InstanceId,
        bytes: &[u8],
    ) -> Result<InputOutcome, SessionInputError> {
        let record = decode_event(bytes)
            .map_err(|error| self.refuse(iid, "", InputError::InvalidEvent(error)))?;
        let Some(slot) = self.instances.get_mut(iid) else {
            let detached = InputError::ViewerUnavailable(
                lattice_deck_bridge::ViewerUnavailable::ViewerNotReady,
            );
            return Err(self.refuse(iid, &record.key, detached));
        };
        let intents = match slot.bridge.handle_input(&record) {
            Ok(intents) => intents,
            Err(error) => return Err(self.refuse(iid, &record.key, error)),
        };
        let (mut queued, mut refused) = (0, 0);
        for intent in intents {
            match slot.queue.push(intent) {
                Ok(()) => queued += 1,
                Err(intent) => {
                    refused += 1;
                    // The instance is in the directory, so recording succeeds.
                    drop(self.model.record_refusal(
                        &self.worker,
                        iid,
                        INTENT_QUEUE_FULL,
                        &intent_label(&intent),
                    ));
                }
            }
        }
        Ok(InputOutcome::Viewer { queued, refused })
    }

    fn refuse(&mut self, iid: &InstanceId, label: &str, error: InputError) -> SessionInputError {
        // A refusal of an instance absent from the directory has no notice.
        drop(
            self.model
                .record_refusal(&self.worker, iid, error.code(), label),
        );
        SessionInputError::Viewer(error)
    }

    /// Ingests a moved directory into the model and the record table.
    fn sync_directory(&mut self) -> bool {
        let position = self.directory.resume_point();
        let Some(root) = self.directory.state().cloned() else {
            return false;
        };
        if self.directory_seen == Some(position) {
            return false;
        }
        if self.model.ingest_directory(&self.worker, &root).is_err() {
            return false;
        }
        self.directory_seen = Some(position);
        self.records = entries(&root);
        self.attachments_stale = true;
        true
    }

    /// Attaches or detaches viewers so exactly the instances the model needs
    /// a viewer for keep one (ID-14..17).
    fn reconcile_attachments(&mut self) {
        // WS-47: leaving `/instances` drops the bridge, link, and queue; so
        // does losing the last reason for a viewer (ID-17).
        let detached: Vec<InstanceId> = self
            .instances
            .keys()
            .filter(|iid| !self.model.needs_viewer(&self.worker, iid))
            .cloned()
            .collect();
        for iid in detached {
            self.instances.remove(&iid);
            // Nothing a detached viewer rendered stays on screen.
            self.model.detach_viewer(&self.worker, &iid);
        }
        let records: Vec<(InstanceId, Entry)> = self
            .records
            .iter()
            .filter(|(iid, _)| self.model.needs_viewer(&self.worker, iid))
            .map(|(iid, entry)| (iid.clone(), entry.clone()))
            .collect();
        for (iid, entry) in records {
            match self.instances.get_mut(&iid) {
                None if entry.live => self.attach(iid, &entry),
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

/// Reports a finished call: failures become notices, `ok` changes nothing
/// shown because state arrives only through the replica (WH-45, FB-26).
fn finish_call(
    slot: &mut InstanceSlot,
    model: &mut DeckModel,
    worker: &WorkerId,
    iid: &InstanceId,
) -> bool {
    let Some((label, outcome)) = slot.queue.take_finished() else {
        return false;
    };
    let Some(code) = outcome.failure_code() else {
        return false;
    };
    model.record_refusal(worker, iid, code, &label).is_ok()
}

#[expect(
    clippy::expect_used,
    reason = "INSTANCES_STREAM is the constant `/instances`, which satisfies SP-83..85, so replica construction cannot fail"
)]
fn directory_replica() -> Replica {
    Replica::new(ReplicaConfig {
        stream: INSTANCES_STREAM.to_owned(),
        schema_version: DIRECTORY_SCHEMA_VERSION,
        registry: instances_registry_v1(),
    })
    .expect("`/instances` is a valid stream name")
}

/// A fresh `/instances/<iid>/state` replica with the app's state schema.
fn state_replica(iid: &InstanceId, schema: AppSchema) -> Option<Replica> {
    Replica::new(ReplicaConfig {
        stream: instance_state_stream_name(iid),
        schema_version: schema.schema_version,
        registry: (schema.registry)(),
    })
    .ok()
}
