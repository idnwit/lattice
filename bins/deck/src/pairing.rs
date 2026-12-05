//! The deck side of pairing behind the Add worker dialog (specs/core/01-connectivity.md, Pairing flow;
//! D66).
//!
//! The deck transport ([`DeckNet`]) is bound at start. `Add` parses the pasted connect info
//! ([`parse_connect_info`]), then a task connects to the worker through the one connect
//! method and runs the pair request ([`DeckNet::pair`]); the worker is saved before the
//! dialog shows `paired`. The deck serves no pairing and holds no secret: it registers at no
//! relay and needs none to pair.
//!
//! The connect info holds the pair-key: it goes from the paste field to the dial, never to a
//! log.

use std::rc::Rc;

use lattice_deck_core::{
    ActiveWorker, DeckFiles, PairedWorker, RECONNECT_FIRST, Selected, WorkerList,
    parse_connect_info,
};
use nsh_core::prelude::*;
use tokio::sync::watch;

use crate::add_worker::AddWorkerDialog;
use crate::net::DeckNet;
use crate::queue::{Cmd, CmdTx};

/// The deck transport once bound.
pub(crate) struct Endpoint {
    /// The deck transport; the link dials from it too.
    pub(crate) net: Rc<DeckNet>,
}

/// The endpoint once bound; `Err` holds the code when it could not be.
pub(crate) type Ready = Option<Result<Rc<Endpoint>, String>>;

/// What the pairing tasks read and write. `Copy`.
#[derive(Clone, Copy)]
pub(crate) struct Pairing {
    pub(crate) dialog: Signal<AddWorkerDialog>,
    pub(crate) workers: Signal<WorkerList>,
    /// The worker the link dials and the rail selects (specs/core/01-connectivity.md, UI rules 9–12).
    pub(crate) active: Signal<ActiveWorker>,
    /// `<data dir>/deck`; `None` when it cannot be made.
    pub(crate) files: Stored<Option<DeckFiles>>,
    /// The link's command queue, told about the new worker.
    pub(crate) cmds: Stored<CmdTx>,
    /// The pairing endpoint, once bound.
    pub(crate) endpoint: Stored<watch::Receiver<Ready>>,
    /// The deck root's owner: the tasks outlive the view that started them.
    pub(crate) owner: Owner,
}

impl Pairing {
    /// Binds the deck transport for the life of the deck; `ready` feeds [`Pairing::endpoint`].
    pub(crate) fn start(self, ready: watch::Sender<Ready>) {
        self.owner.run(|| {
            spawn(async move {
                match bind(self).await {
                    Ok(endpoint) => {
                        ready.send_replace(Some(Ok(endpoint)));
                    }
                    Err(code) => {
                        tracing::warn!(code, "no deck transport");
                        ready.send_replace(Some(Err(code)));
                    }
                }
            });
        });
    }

    /// `+`: shows the dialog.
    pub(crate) fn open(self) {
        self.dialog.update(AddWorkerDialog::open);
    }

    /// Close or `Escape`.
    pub(crate) fn close(self) {
        self.dialog.update(AddWorkerDialog::close);
    }

    /// `Add` with the pasted connect info: parses it, then dials the worker (rules 5–11).
    pub(crate) fn add(self, text: &str) {
        let mut generation = None;
        self.dialog.update(|d| generation = d.add());
        let Some(generation) = generation else {
            return;
        };
        let info = match parse_connect_info(text) {
            Ok(info) => info,
            Err(code) => {
                self.dialog
                    .update(|d| d.finish(generation, Err(code.to_owned())));
                return;
            }
        };
        self.owner.run(|| {
            spawn(async move {
                let result = match endpoint(self).await {
                    Ok(endpoint) => endpoint.net.pair(&info).await,
                    Err(code) => Err(code),
                };
                match result {
                    Ok(worker) => self.paired(generation, &worker),
                    Err(code) => {
                        tracing::info!(code, "pairing failed");
                        self.dialog.update(|d| d.finish(generation, Err(code)));
                    }
                }
            });
        });
    }

    /// A press on rail entry `i` (UI rule 10): that worker turns active and the link
    /// switches to it. A press on the active entry changes nothing.
    pub(crate) fn select(self, i: usize) {
        let list = self.workers.get();
        let Some(worker) = list.workers().get(i).cloned() else {
            return;
        };
        let mut selected = Selected::Unknown;
        self.active
            .update(|a| selected = a.select(&list, worker.id()));
        if selected != Selected::Changed {
            return;
        }
        tracing::info!(name = %worker.name, "active worker picked on the rail");
        // On a full queue a task waits for room: a switch is never lost (`crate::queue`).
        self.cmds
            .get()
            .send_or_later(self.owner, Cmd::Worker(worker), |_| {
                tracing::warn!("link task gone; the picked worker does not link");
            });
    }

    /// A worker paired (rule 9): reload the rail, make it active (UI rule 7), then link to
    /// it after `RECONNECT_FIRST` unless another worker was picked meanwhile.
    fn paired(self, generation: u64, worker: &PairedWorker) {
        tracing::info!(name = %worker.name, "worker paired from the deck");
        let list = self.files.with(|f| f.as_ref().map(DeckFiles::workers));
        match list {
            Some(Ok(list)) => self.workers.set(list),
            // Saved, but not read back: the rail still shows it.
            _ => self.workers.update(|l| l.add(worker.clone())),
        }
        let list = self.workers.get();
        self.active.update(|a| {
            if a.select(&list, worker.id()) == Selected::Unknown {
                tracing::warn!("a paired worker is missing from the worker list");
            }
        });
        self.dialog
            .update(|d| d.finish(generation, Ok(worker.name.clone())));
        let (worker, tx) = (worker.clone(), self.cmds.get());
        self.owner.run(|| {
            spawn(async move {
                timer(RECONNECT_FIRST).await;
                if self.active.with(ActiveWorker::id) != Some(worker.id()) {
                    return;
                }
                // On a full queue a task waits for room: a switch is never lost (`crate::queue`).
                tx.send_or_later(self.owner, Cmd::Worker(worker), |_| {
                    tracing::warn!("link task gone; the new worker links on the next start");
                });
            });
        });
    }
}

/// Binds the deck transport (deck key, direct only).
async fn bind(pairing: Pairing) -> Result<Rc<Endpoint>, String> {
    let files = pairing
        .files
        .get()
        .ok_or_else(|| "deck.data_dir".to_owned())?;
    let net = Rc::new(DeckNet::bind(files).await?);
    Ok(Rc::new(Endpoint { net }))
}

/// The bound endpoint, waiting for the bind when it is still running.
async fn endpoint(pairing: Pairing) -> Result<Rc<Endpoint>, String> {
    let mut rx = pairing.endpoint.get();
    let ready = rx
        .wait_for(Option::is_some)
        .await
        .map_err(|_| "deck.pairing_endpoint".to_owned())?
        .clone();
    ready.unwrap_or_else(|| Err("deck.pairing_endpoint".to_owned()))
}
