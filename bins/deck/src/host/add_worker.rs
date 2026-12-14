//! Host side of the add-worker surface: validation, atomic pin persistence,
//! live pin application, rail updates, and clipboard copy
//! (`docs/specs/ui/09-add-worker.md`, PAIR-49 to PAIR-53).

use gpui::{ClipboardItem, Context};
use lattice_deck_gpui::Delivery;
use lattice_deck_model::WorkerId;
use lattice_deck_model::{AddWorkerFrame, LinkState, WorkerConfig};
use lattice_link_contract::NodeId;
use lattice_node::LivePinError;
use lattice_pairing::{PeerPin, Role, parse_payload};
use lattice_reliable_contract::ReliableConn;

use super::{DeckHost, WorkerBinding};

use crate::link::Connection;
use crate::startup::{worker_id, worker_title};
use crate::uplink;

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    /// Handles one add-worker submission while the paste dialog is open.
    pub(super) fn submit_add_worker(&mut self, payload: &str, cx: &mut Context<Self>) -> Delivery {
        self.apply_add_worker(payload, cx);
        Delivery::Accepted
    }

    /// Handles the result-surface copy action (AW-14).
    pub(super) fn copy_deck_payload(&mut self, cx: &mut Context<Self>) -> Delivery {
        let payload = match self.model.shell_frame().add_worker() {
            AddWorkerFrame::Result(result) => result.deck_payload().to_owned(),
            AddWorkerFrame::Closed | AddWorkerFrame::Dialog(_) => return Delivery::Refused,
        };
        cx.write_to_clipboard(ClipboardItem::new_string(payload));
        Delivery::Accepted
    }

    fn apply_add_worker(&mut self, payload: &str, cx: &mut Context<Self>) {
        let (pin, worker) = match self.parse_add_worker(payload) {
            Ok(candidate) => candidate,
            Err(code) => {
                self.model.report_add_worker_error(code);
                return;
            }
        };
        let peer = pin.peer_id();
        let chains = pin.chains();
        // PAIR-50: persist atomically before any runtime effect; a failed
        // write applies nothing (PAIR-53).
        let deck_payload = match self.persist_add_worker(peer, pin.clone()) {
            Ok(rendered) => rendered,
            Err(code) => {
                self.model.report_add_worker_error(code);
                return;
            }
        };
        // PAIR-51: install the new or replacement pin into the running node.
        if let Err(error) = self.io.live_pin(peer, chains) {
            self.reject_live_pin(peer, error);
            return;
        }
        let title = worker_title(peer, pin.name());
        let is_new = !self.workers.contains_key(&worker);
        tracing::info!(peer = %peer, is_new, "add-worker pinned");
        let link = if is_new {
            self.workers.insert(
                worker.clone(),
                WorkerBinding {
                    peer,
                    connection: Connection::Dialing,
                    status: None,
                    session: None,
                },
            );
            LinkState::Connecting
        } else {
            self.link_of(&worker).unwrap_or(LinkState::Connecting)
        };
        self.model
            .upsert_worker(WorkerConfig::new(worker.clone(), title.clone(), link));
        self.model
            .report_add_worker_pinned(worker.clone(), title, deck_payload);
        if is_new {
            let uplink = self.io.uplink(peer);
            let entity = cx.entity();
            uplink::follow(&entity, uplink, &mut *cx);
        }
    }

    /// Validates a pasted payload and logs the stable failure code only.
    fn parse_add_worker(&self, payload: &str) -> Result<(PeerPin, WorkerId), &'static str> {
        let local = self.io.local_peer_id();
        let pin = parse_payload(payload, local, Role::Deck).map_err(|error| {
            tracing::warn!(code = error.code(), "add-worker payload rejected");
            error.code()
        })?;
        let worker = worker_id(pin.peer_id()).ok_or_else(|| {
            tracing::warn!(code = "pair.peer_id", "add-worker peer id unusable");
            "pair.peer_id"
        })?;
        Ok((pin, worker))
    }

    /// Persists the pin and logs only the stable failure code on error.
    fn persist_add_worker(&mut self, peer: NodeId, pin: PeerPin) -> Result<String, &'static str> {
        self.io.persist_pin(pin).map_err(|error| {
            tracing::warn!(
                peer = %peer,
                code = error.code(),
                "add-worker pin write failed"
            );
            error.code()
        })
    }

    /// PAIR-54..56: restore the previous atomic configuration; if the
    /// restoring write fails, report config.io and keep the persisted pin
    /// for the next node start.
    fn reject_live_pin(&mut self, peer: NodeId, error: LivePinError) {
        let (code, restored) = match self.io.restore_pin() {
            Ok(()) => (live_pin_code(error), true),
            Err(restore_error) => (restore_error.code(), false),
        };
        tracing::warn!(
            peer = %peer,
            code,
            rejection = error.code(),
            restored,
            "add-worker live pin rejected"
        );
        self.model.report_add_worker_error(code);
    }
}

/// Live-pin rejection codes are owned by `docs/specs/core/07-pairing.md`.
fn live_pin_code(error: LivePinError) -> &'static str {
    error.code()
}
