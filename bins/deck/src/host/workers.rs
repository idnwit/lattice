//! Per-worker bindings and their startup initialization.

use std::collections::BTreeMap;
use std::error::Error;

use lattice_deck_model::{DeckModel, LinkState, WorkerConfig, WorkerId};
use lattice_deck_session::DeckSession;
use lattice_link_contract::NodeId;
use lattice_node::PeerStatus;

use crate::link::Connection;
use crate::startup::{PinnedWorker, worker_id};

/// One pinned worker's connection and session binding.
pub(crate) struct WorkerBinding<C> {
    /// Worker peer identity.
    pub(crate) peer: NodeId,
    /// Connection state of the current binding (RC-16).
    pub(crate) connection: Connection,
    /// Last core status snapshot of this peer.
    pub(crate) status: Option<PeerStatus>,
    /// Session of the current connection, rebuilt on every new one.
    pub(crate) session: Option<Box<DeckSession<C>>>,
}

/// Inserts every pinned worker into `model` and returns its unbound binding,
/// activating `selected` when given.
pub(crate) fn initial_bindings<C>(
    model: &mut DeckModel,
    workers: Vec<PinnedWorker>,
    selected: Option<NodeId>,
) -> Result<BTreeMap<WorkerId, WorkerBinding<C>>, Box<dyn Error>> {
    let mut bindings = BTreeMap::new();
    for worker in workers {
        let id = worker_id(worker.peer).ok_or("peer id fits a worker id")?;
        model.upsert_worker(WorkerConfig::new(
            id.clone(),
            worker.title,
            LinkState::Connecting,
        ));
        bindings.insert(
            id,
            WorkerBinding {
                peer: worker.peer,
                connection: Connection::Dialing,
                status: None,
                session: None,
            },
        );
    }
    if let Some(peer) = selected {
        let id = worker_id(peer).ok_or("--worker names no pinned worker")?;
        model
            .select_worker(&id)
            .map_err(|_| "--worker names no pinned worker")?;
    }
    Ok(bindings)
}
