//! One attached instance: bridge, its state-stream link, and intent queue.

use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use lattice_app_package::PackageId;
use lattice_deck_bridge::{DeckBridge, RenderOutcome, StateRefresh};
use lattice_deck_model::{DeckModel, WorkerId};
use lattice_view_tree::{ViewTree, encode_tree};
use lattice_wasm_runtime::RenderEnv;
use lattice_workspace::InstanceId;

use lattice_sync_replica::{Phase, Replica, ReplicaInput};
use tokio::sync::oneshot;

use crate::link::LinkSlot;
use crate::queue::IntentQueue;
use crate::viewers::{AppSchema, ViewerPackages};

/// Consecutive fresh state subscriptions without reaching `Live` (WH-31:
/// resubscription timing is deck policy).
const MAX_RESUBSCRIBES: u32 = 3;

/// Viewer attachment of one live instance with a deck-local viewer.
///
/// Dropping the slot drops the bridge, the `/instances/<iid>/state` link, and
/// every unwritten intent (WS-47, WH-50).
pub(crate) struct InstanceSlot {
    /// Package of the attached viewer, whose settings it gets (ST-47).
    package: PackageId,
    pub(crate) bridge: DeckBridge,
    pub(crate) link: LinkSlot,
    pub(crate) queue: IntentQueue,
    /// State schema of the attached viewer's app, for resubscription.
    pub(crate) schema: AppSchema,
    /// Last seen directory phase was `running` or `degraded`.
    pub(crate) live: bool,
    /// Fresh subscriptions since the state replica was last `Live`.
    resubscribes: u32,
    /// The model already shows the unavailable placeholder for a viewer
    /// failure; cleared once the viewer is ready again.
    unavailable_shown: bool,
    /// Environment of the last render; a change re-renders (WR-59, FC-10).
    env: Option<RenderEnv>,
    /// The one in-flight viewer app query call (WH-67, WH-68).
    query: Option<QueryInFlight>,
}

/// One 1.1.0 viewer query call in flight toward the worker (WH-68).
struct QueryInFlight {
    method: String,
    generation: u64,
    reply: oneshot::Receiver<Option<Vec<u8>>>,
    state: QueryState,
}

enum QueryState {
    Pending,
    Finished(Option<Vec<u8>>),
}

impl QueryInFlight {
    fn new(method: String, generation: u64, reply: oneshot::Receiver<Option<Vec<u8>>>) -> Self {
        Self {
            method,
            generation,
            reply,
            state: QueryState::Pending,
        }
    }

    fn poll(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        if matches!(self.state, QueryState::Finished(_)) {
            return Poll::Ready(());
        }
        match Pin::new(&mut self.reply).poll(cx) {
            Poll::Ready(result) => {
                self.state = QueryState::Finished(result.unwrap_or(None));
                Poll::Ready(())
            }
            Poll::Pending => Poll::Pending,
        }
    }

    fn is_finished(&self) -> bool {
        matches!(self.state, QueryState::Finished(_))
    }

    fn into_finished(self) -> (String, u64, Option<Vec<u8>>) {
        match self.state {
            QueryState::Finished(response) => (self.method, self.generation, response),
            QueryState::Pending => (self.method, self.generation, None),
        }
    }
}

impl InstanceSlot {
    pub(crate) fn new(
        package: PackageId,
        schema: AppSchema,
        bridge: DeckBridge,
        link: LinkSlot,
    ) -> Self {
        Self {
            package,
            bridge,
            link,
            queue: IntentQueue::default(),
            schema,
            live: true,
            resubscribes: 0,
            unavailable_shown: false,
            env: None,
            query: None,
        }
    }

    /// Hands the viewer its resolved settings; equal ones change nothing
    /// (ST-39, ST-41).
    pub(crate) fn apply_settings(&mut self, viewers: &ViewerPackages) {
        if let Some(snapshot) = viewers.settings_snapshot(&self.package) {
            // A viewer that fails on its settings is retired by the bridge,
            // and the next render shows the placeholder (WR-49).
            drop(self.bridge.replace_settings_snapshot(snapshot));
        }
    }

    /// Starts the one pending viewer query call toward the worker.
    pub(crate) fn start_query(
        &mut self,
        method: String,
        generation: u64,
        reply: oneshot::Receiver<Option<Vec<u8>>>,
    ) {
        self.query = Some(QueryInFlight::new(method, generation, reply));
    }

    /// Whether one viewer query call is currently in flight.
    pub(crate) fn has_query_in_flight(&self) -> bool {
        self.query.is_some()
    }

    /// Drops an in-flight query bound to an older viewer generation so it
    /// cannot block the current viewer from starting its own query.
    pub(crate) fn discard_stale_query(&mut self) {
        if self
            .query
            .as_ref()
            .is_some_and(|query| query.generation != self.bridge.viewer_generation())
        {
            self.query = None;
        }
    }

    /// Delivers a finished query call's response, or `None` after a reset,
    /// to the viewer through `query-result` (WH-68).
    pub(crate) fn deliver_finished_query(&mut self) {
        if let Some(query) = self.query.as_mut() {
            let mut cx = Context::from_waker(Waker::noop());
            let _poll = query.poll(&mut cx);
        }
        let finished = self.query.as_ref().is_some_and(|query| query.is_finished());
        if !finished {
            return;
        }
        let Some(query) = self.query.take() else {
            return;
        };
        let (method, generation, response) = query.into_finished();
        if generation != self.bridge.viewer_generation() {
            // The viewer instance was recreated while the query was in
            // flight; the stale reply must not reach the new viewer.
            return;
        }
        // A failed export follows WR-49: the bridge marks the viewer
        // unavailable and the following render shows the placeholder.
        drop(
            self.bridge
                .deliver_query_result_for(generation, &method, response.as_deref()),
        );
    }

    /// Subscribes again over `link` (WH-20, WH-30): with `fresh`, which
    /// replaces a failed replica, else with the retained replica so its
    /// `hello` resumes; the viewer and its baseline stay (VT-31).
    pub(crate) fn resubscribe(&mut self, fresh: Option<Replica>, link: LinkSlot) {
        match fresh {
            Some(replica) => self.bridge.replace_replica(replica),
            None => self
                .bridge
                .handle_replica_input(ReplicaInput::ChannelClosed),
        }
        self.link = link;
        self.resubscribes = self.resubscribes.saturating_add(1);
    }

    /// Moves the state subscription to a new connection's `link`, keeping
    /// the replica so its `hello` resumes from the watermark (RC-8).
    pub(crate) fn rebind(&mut self, link: LinkSlot) {
        self.bridge
            .handle_replica_input(ReplicaInput::ChannelClosed);
        self.link = link;
        self.resubscribes = 0;
    }

    /// Whether a live instance lost its state link and may subscribe again.
    ///
    /// At most `MAX_RESUBSCRIBES` fresh subscriptions follow each other
    /// without the replica reaching `Live`, so a refusing worker cannot
    /// drive a tight loop; the next live directory transition resets it.
    pub(crate) fn needs_resubscribe(&mut self) -> bool {
        if self.bridge.replica().phase() == Phase::Live {
            self.resubscribes = 0;
        }
        self.live && self.link.is_closed() && self.resubscribes < MAX_RESUBSCRIBES
    }

    /// A non-live to live directory transition always resubscribes.
    pub(crate) fn reset_resubscribes(&mut self) {
        self.resubscribes = 0;
    }

    /// Feeds state-stream frames to the bridge's replica.
    pub(crate) fn pump_replica(&mut self) -> usize {
        self.link.pump_with(
            &mut self.bridge,
            DeckBridge::handle_replica_input,
            DeckBridge::poll_replica_output,
        )
    }

    /// Reloads moved committed state and applies the tree rendered with `env`.
    ///
    /// Renders when state moved or `env` differs from the last render. Only
    /// confirmed replica state ever renders; accepted, incompatible, and
    /// malformed outcomes reach the model through the same VE-29 gate.
    /// Malformed trees preserve the rendering baseline and block input until
    /// the next accepted tree (IE-48). Returns whether the model changed.
    pub(crate) fn render_into(
        &mut self,
        model: &mut DeckModel,
        worker: &WorkerId,
        iid: &InstanceId,
        env: RenderEnv,
    ) -> bool {
        // WR-49: committed state without a ready viewer means a failed
        // `load`, `render`, or re-creation; show the unavailable placeholder.
        let refresh = self.bridge.refresh_state();
        if refresh != StateRefresh::NoCommittedState && !self.bridge.viewer_ready() {
            return self.show_unavailable(model, worker, iid);
        }
        self.unavailable_shown = false;
        if !self.bridge.render_pending() && self.env.as_ref() == Some(&env) {
            return false;
        }
        let rendered = self.bridge.render(&env);
        self.env = Some(env);
        let bytes = match rendered {
            Ok(RenderOutcome::Accepted { .. }) => self.bridge.baseline().map(encode_tree),
            Ok(RenderOutcome::Incompatible { vocabulary_version }) => {
                Some(encode_tree(&ViewTree {
                    vocabulary_version,
                    nodes: Vec::new(),
                }))
            }
            Ok(RenderOutcome::Malformed { .. }) => {
                return model.apply_malformed_tree(worker, iid).is_ok();
            }
            // WR-49: a `render` trap shows the unavailable placeholder until
            // a later accepted or incompatible tree replaces it (WR-51).
            Ok(RenderOutcome::RenderFailed { .. }) => {
                return self.show_unavailable(model, worker, iid);
            }
            Ok(_) | Err(_) => None,
        };
        bytes.is_some_and(|bytes| model.apply_view_tree(worker, iid, &bytes).is_ok())
    }

    /// Marks the unavailable placeholder once per viewer failure; returns
    /// whether the model changed.
    fn show_unavailable(
        &mut self,
        model: &mut DeckModel,
        worker: &WorkerId,
        iid: &InstanceId,
    ) -> bool {
        if self.unavailable_shown {
            return false;
        }
        self.unavailable_shown = model.set_viewer_unavailable(worker, iid, true).is_ok();
        self.unavailable_shown
    }

    /// Ready when the link can pump or a call or intent finished.
    pub(crate) fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        let link = self.link.poll_ready(cx);
        let call = self.queue.poll_ready(cx);
        let query = match self.query.as_mut() {
            Some(query) => query.poll(cx),
            None => Poll::Pending,
        };
        if link.is_ready() || call.is_ready() || query.is_ready() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}
