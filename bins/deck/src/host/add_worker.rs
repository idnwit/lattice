//! Host side of the add-worker dialog: validation, the one attempt in flight,
//! and what becomes of it (`docs/specs/ui/09-add-worker.md`).
//!
//! The deck dials a new worker at once, but the worker enters the rail only
//! when its pin is paired (AW-14). Until then its connection and followers
//! wait here; the session starts over that same connection.

use gpui::{Context, Task};
use lattice_deck_model::{LinkState, WorkerConfig, WorkerId};
use lattice_link_contract::NodeId;
use lattice_node::{PeerStatus, PinState, PinStates};
use lattice_pairing::{PeerPin, Role, parse_payload};
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;

use super::{DeckHost, WorkerBinding};
use crate::link::Connection;
use crate::startup::{relay_host, worker_id, worker_title};
use crate::uplink;

/// The one attempt in flight (AW-19).
pub(super) struct PendingAdd<C: ReliableConn> {
    peer: NodeId,
    worker: WorkerId,
    title: String,
    relay_host: String,
    /// The connection of a worker that is not in the rail yet; `None` when a
    /// known worker is paired again, whose binding stays as it is (AW-15).
    link: Option<PendingLink<C>>,
}

/// What the followers of a not yet listed worker have reported.
struct PendingLink<C: ReliableConn> {
    connection: Connection,
    status: Option<PeerStatus>,
    rpc: Option<RpcConn<C>>,
    /// Dropping them stops the dialing.
    followers: Vec<Task<()>>,
}

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    /// Starts one attempt from the pasted pair info (AW-7, AW-8).
    pub(super) fn submit_add_worker(&mut self, payload: &str, cx: &mut Context<Self>) {
        let (pin, worker) = match self.parse_add_worker(payload) {
            Ok(candidate) => candidate,
            Err(code) => return self.model.report_add_worker_error(code),
        };
        let peer = pin.peer_id();
        // Pending: nothing is written until the worker is really reached.
        if let Err(code) = self.io.add_pin(pin.clone()) {
            tracing::warn!(peer = %peer, code, "add-worker pin refused");
            return self.model.report_add_worker_error(code);
        }
        let title = worker_title(peer, pin.name());
        let link = (!self.workers.contains_key(&worker)).then(|| {
            let uplink = self.io.uplink(peer);
            let followers = uplink::follow(&cx.entity(), uplink, cx);
            PendingLink {
                connection: Connection::Dialing,
                status: None,
                rpc: None,
                followers: followers.into(),
            }
        });
        tracing::info!(peer = %peer, is_new = link.is_some(), "add-worker pending");
        self.model.report_add_worker_connecting(title.clone());
        self.adding = Some(PendingAdd {
            peer,
            worker,
            title,
            relay_host: relay_host(&pin),
            link,
        });
    }

    /// Stops the attempt in flight, because its dialog closed (AW-12).
    pub(super) fn cancel_add(&mut self, cx: &mut Context<Self>) {
        let Some(peer) = self.adding.as_ref().map(|adding| adding.peer) else {
            return;
        };
        self.io.cancel_pin(peer);
        let states = self.io.pin_states();
        let paired =
            states.is_some_and(|states| states.borrow().get(&peer) == Some(&PinState::Paired));
        if paired {
            // The pin was saved before the cancel, so the worker is paired.
            // Deferred: the view is being updated by this very input.
            let host = cx.entity();
            cx.defer(move |cx| host.update(cx, Self::finish_add));
        } else {
            tracing::info!(peer = %peer, "add-worker cancelled");
            self.adding = None;
        }
    }

    /// Applies what became of the pin of the attempt in flight.
    pub(crate) fn set_pin_states(&mut self, states: &PinStates, cx: &mut Context<Self>) {
        let Some(state) = self
            .adding
            .as_ref()
            .and_then(|adding| states.get(&adding.peer))
        else {
            return;
        };
        match *state {
            PinState::Pending { deadline } => self.model.report_add_worker_deadline(deadline),
            PinState::Paired => return self.finish_add(cx),
            PinState::Expired { .. } => self.fail_add("pair.timeout"),
            PinState::Failed { code, .. } => self.fail_add(code),
        }
        self.show(cx);
    }

    /// Keeps the dialog open with `code`; the rail and every older pairing
    /// stay as they were (AW-15, AW-16).
    fn fail_add(&mut self, code: &'static str) {
        let Some(adding) = self.adding.take() else {
            return;
        };
        tracing::warn!(peer = %adding.peer, code, "add-worker failed");
        self.model.report_add_worker_error(code);
    }

    /// Puts the paired worker in the rail, selects it, and says so (AW-13).
    fn finish_add(&mut self, cx: &mut Context<Self>) {
        let Some(adding) = self.adding.take() else {
            return;
        };
        let PendingAdd {
            peer,
            worker,
            title,
            relay_host,
            link,
        } = adding;
        tracing::info!(peer = %peer, "add-worker paired");
        match link {
            Some(link) => self.list_worker(peer, &worker, title.clone(), relay_host, link, cx),
            None => {
                if let Some(binding) = self.workers.get_mut(&worker) {
                    binding.relay_host = relay_host;
                }
                let link = self.link_of(&worker).unwrap_or(LinkState::Connecting);
                self.model
                    .upsert_worker(WorkerConfig::new(worker.clone(), title.clone(), link));
                self.relink(&worker, cx);
            }
        }
        if let Err(error) = self.model.report_add_worker_paired(&worker) {
            tracing::error!(peer = %peer, %error, "paired worker not listed");
        }
        self.show(cx);
        if let Some(view) = self.view.as_ref().and_then(gpui::WeakEntity::upgrade) {
            view.update(cx, |view, cx| view.show_paired_notice(title, cx));
        }
    }

    /// Lists a new worker over the connection it already has.
    fn list_worker(
        &mut self,
        peer: NodeId,
        worker: &WorkerId,
        title: String,
        relay_host: String,
        link: PendingLink<C>,
        cx: &mut Context<Self>,
    ) {
        self.workers.insert(
            worker.clone(),
            WorkerBinding {
                peer,
                relay_host,
                connection: link.connection,
                status: link.status,
                session: None,
                followers: link.followers,
            },
        );
        let state = self.link_of(worker).unwrap_or(LinkState::Connecting);
        self.model
            .upsert_worker(WorkerConfig::new(worker.clone(), title, state));
        if let Some(rpc) = link.rpc {
            self.bind(peer, rpc, cx);
        }
    }

    fn pending_link(&mut self, peer: NodeId) -> Option<&mut PendingLink<C>> {
        let adding = self.adding.as_mut().filter(|adding| adding.peer == peer)?;
        adding.link.as_mut()
    }

    /// Keeps the connection of a worker that is not listed yet.
    pub(super) fn hold_connection(&mut self, peer: NodeId, rpc: RpcConn<C>) {
        if let Some(link) = self.pending_link(peer) {
            link.connection = Connection::Open;
            link.rpc = Some(rpc);
        }
    }

    /// Records a connection change of a worker that is not listed yet.
    pub(super) fn hold_connection_change(&mut self, peer: NodeId, connection: Connection) {
        if let Some(link) = self.pending_link(peer) {
            link.connection = connection;
            if matches!(connection, Connection::Closed { .. }) {
                link.rpc = None;
            }
        }
    }

    /// Records a status of a worker that is not listed yet.
    pub(super) fn hold_status(&mut self, peer: NodeId, status: Option<PeerStatus>) {
        if let Some(link) = self.pending_link(peer) {
            link.status = status;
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
}
