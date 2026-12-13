//! One attached instance: bridge, its state-stream link, and intent queue.

use std::task::{Context, Poll};

use lattice_deck_bridge::{DeckBridge, RenderOutcome};
use lattice_deck_model::{DeckModel, WorkerId};
use lattice_view_tree::{ViewTree, encode_tree};
use lattice_wasm_runtime::RenderEnv;
use lattice_workspace::InstanceId;

use crate::link::LinkSlot;
use crate::queue::IntentQueue;

/// Viewer attachment of one live instance with a deck-local viewer.
///
/// Dropping the slot drops the bridge, the `/instances/<iid>/state` link, and
/// every waiting intent (WS-47, WH-50).
pub(crate) struct InstanceSlot {
    pub(crate) bridge: DeckBridge,
    pub(crate) link: LinkSlot,
    pub(crate) queue: IntentQueue,
}

impl InstanceSlot {
    pub(crate) fn new(bridge: DeckBridge, link: LinkSlot) -> Self {
        Self {
            bridge,
            link,
            queue: IntentQueue::default(),
        }
    }

    /// Feeds state-stream frames to the bridge's replica.
    pub(crate) fn pump_replica(&mut self) -> usize {
        self.link.pump_with(
            &mut self.bridge,
            DeckBridge::handle_replica_input,
            DeckBridge::poll_replica_output,
        )
    }

    /// Reloads moved committed state and applies the rendered tree.
    ///
    /// Only confirmed replica state ever renders; accepted and incompatible
    /// outcomes reach the model through the same VE-29 gate. Returns whether
    /// the model changed.
    pub(crate) fn render_into(
        &mut self,
        model: &mut DeckModel,
        worker: &WorkerId,
        iid: &InstanceId,
    ) -> bool {
        // The refresh outcome is visible later through `render`.
        drop(self.bridge.refresh_state());
        if !self.bridge.render_pending() {
            return false;
        }
        // TBD: focus context is not exposed by the deck model yet; worker-mode
        // demo instances carry no project, so the environment names only the
        // instance.
        let env = RenderEnv {
            instance: iid.as_str().to_owned(),
            project: None,
            focused_instance: None,
            focused_project: None,
        };
        let bytes = match self.bridge.render(&env) {
            Ok(RenderOutcome::Accepted { .. }) => self.bridge.baseline().map(encode_tree),
            Ok(RenderOutcome::Incompatible { vocabulary_version }) => {
                Some(encode_tree(&ViewTree {
                    vocabulary_version,
                    nodes: Vec::new(),
                }))
            }
            Ok(_) | Err(_) => None,
        };
        bytes.is_some_and(|bytes| model.apply_view_tree(worker, iid, &bytes).is_ok())
    }

    /// Ready when the link can pump or the in-flight call finished.
    pub(crate) fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        let link = self.link.poll_ready(cx);
        let call = self.queue.poll_ready(cx);
        if link.is_ready() || call.is_ready() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}
