//! Host side of the add-worker surface: validation, atomic pin persistence,
//! live pin application, rail updates, and clipboard copy
//! (`docs/specs/ui/09-add-worker.md`, PAIR-49 to PAIR-53).

use gpui::{ClipboardItem, Context};
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{AddWorkerFrame, LinkState, WorkerConfig};
use lattice_node::LivePinError;
use lattice_pairing::{Role, parse_payload};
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
    ///
    /// At most one submission may be in flight; a duplicate is refused.
    pub(super) fn submit_add_worker(&mut self, payload: &str, cx: &mut Context<Self>) -> Delivery {
        if self.add_worker_in_flight {
            return Delivery::Refused;
        }
        self.add_worker_in_flight = true;
        self.apply_add_worker(payload, cx);
        self.add_worker_in_flight = false;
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
        let local = self.io.local_peer_id();
        let pin = match parse_payload(payload, local, Role::Deck) {
            Ok(pin) => pin,
            Err(error) => {
                self.model.report_add_worker_error(error.code());
                return;
            }
        };
        let peer = pin.peer_id();
        let Some(worker) = worker_id(peer) else {
            self.model.report_add_worker_error("pair.peer_id");
            return;
        };
        let chains = pin.chains();
        // PAIR-50: persist atomically before any runtime effect; a failed
        // write applies nothing (PAIR-53).
        let deck_payload = match self.io.persist_pin(pin.clone()) {
            Ok(rendered) => rendered,
            Err(error) => {
                self.model.report_add_worker_error(error.code());
                return;
            }
        };
        // PAIR-51: install the new or replacement pin into the running node.
        if let Err(error) = self.io.live_pin(peer, chains) {
            self.model.report_add_worker_error(live_pin_code(error));
            return;
        }
        let title = worker_title(peer, pin.name());
        let is_new = !self.workers.contains_key(&worker);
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
}

/// PAIR-51 failures have no pairing error class in `07-pairing.md`; report
/// the node's existing stable live-pin rejection code verbatim.
fn live_pin_code(error: LivePinError) -> &'static str {
    error.code()
}
