//! The deck side of pairing behind the Add worker dialog (specs/01-pairing.md, Invite flow;
//! D53).
//!
//! One pairing endpoint per deck process: the deck transport ([`DeckNet`]), bound at start,
//! serves pairing connections ([`serve_pairings`]) for the deck's whole life. Links dial
//! from the same transport, so the deck holds one registration per relay. It refuses every
//! connection while no invite is `Waiting` (rule 4). The serving task owns the invite
//! (rule 3a). Each invite is a task: through [`Invites`] it puts a new [`PendingInvite`] in
//! the server (the old secret stops working at once), waits for the deck's contact, and
//! ends it after `INVITE_TTL`. Once the serving task ended, the invite ends with
//! `deck.pairing_endpoint`.
//!
//! With a home relay the invite stays `Registering` until `REG_OK`, and the contact is the
//! public address; with relay `none` it is `<advertised ip>:<port>` at once
//! (specs/02-connectivity.md, rules 17–18; D54).
//!
//! The command holds the pairing secret: it goes to the dialog and the clipboard, never to
//! a log.

use std::rc::Rc;

use lattice_deck_core::{
    ActiveWorker, DeckFiles, INVITE_TTL, InviteChange, InvitePhase, Invites, PAIR_TIMEOUT,
    PairedWorker, PairingGone, PairingServer, PendingInvite, RECONNECT_FIRST, Selected, WorkerList,
    random_secret, serve_pairings,
};
use nsh_core::prelude::*;
use tokio::sync::watch;

use crate::data::host_name;
use crate::invite::{InviteCommand, InviteDialog};
use crate::net::DeckNet;
use crate::queue::{Cmd, CmdTx};

/// Saves a paired worker; `Err` is a code.
type Save = Box<dyn Fn(&PairedWorker) -> Result<(), String>>;
/// Hears a pairing after its save.
type Heard = Box<dyn Fn(&PairedWorker)>;

/// The deck's pairing server.
type Server = PairingServer<Save, Heard>;

/// The handle to the pairing server's invite, and the transport it serves on.
pub(crate) struct Endpoint {
    /// Commands to the invite's owner, the serving task.
    invites: Invites,
    /// The deck transport; the link dials from it too.
    pub(crate) net: Rc<DeckNet>,
}

/// The endpoint once bound; `Err` holds the code when it could not be.
pub(crate) type Ready = Option<Result<Rc<Endpoint>, String>>;

/// What the pairing tasks read and write. `Copy`.
#[derive(Clone, Copy)]
pub(crate) struct Pairing {
    pub(crate) dialog: Signal<InviteDialog>,
    pub(crate) workers: Signal<WorkerList>,
    /// The worker the link dials and the rail selects (specs/01-pairing.md, UI rules 9–12).
    pub(crate) active: Signal<ActiveWorker>,
    /// `<data dir>/deck`; `None` when it cannot be made.
    pub(crate) files: Stored<Option<DeckFiles>>,
    /// The link's command queue, told about the new worker.
    pub(crate) cmds: Stored<CmdTx>,
    /// The pairing endpoint, once bound.
    pub(crate) endpoint: Stored<watch::Receiver<Ready>>,
    /// The task of the current invite.
    pub(crate) task: Stored<Option<Spawned<()>>>,
    /// The deck root's owner: the tasks outlive the view that started them.
    pub(crate) owner: Owner,
}

impl Pairing {
    /// Binds the pairing endpoint and serves it for the life of the deck; `ready` feeds
    /// [`Pairing::endpoint`].
    pub(crate) fn start(self, ready: watch::Sender<Ready>) {
        self.owner.run(|| {
            spawn(async move {
                let (endpoint, server) = match bind(self).await {
                    Ok(bound) => bound,
                    Err(code) => {
                        tracing::warn!(code, "no pairing endpoint");
                        ready.send_replace(Some(Err(code)));
                        return;
                    }
                };
                ready.send_replace(Some(Ok(endpoint.clone())));
                let sleep = || timer(PAIR_TIMEOUT);
                let transport = endpoint.net.transport().as_ref();
                let e = serve_pairings(transport, server, sleep).await;
                tracing::warn!(code = e.code(), "pairing endpoint closed");
            });
        });
    }

    /// `+`: shows the dialog, making an invite unless one is still open.
    pub(crate) fn open(self) {
        let mut make = None;
        self.dialog.update(|d| make = d.open());
        if let Some(generation) = make {
            self.begin(generation);
        }
    }

    /// Close or `Escape`.
    pub(crate) fn close(self) {
        self.dialog.update(InviteDialog::close);
    }

    /// `New invite`.
    pub(crate) fn renew(self) {
        let mut make = None;
        self.dialog.update(|d| make = d.renew());
        if let Some(generation) = make {
            self.begin(generation);
        }
    }

    /// `Copy`: the command to the system clipboard.
    pub(crate) fn copy(self) {
        let command = self.dialog.with(|d| d.command().map(|c| c.0.clone()));
        if let Some(command) = command {
            // The write happens either way; the answer only says whether the system took it.
            drop(set_clipboard(command));
        }
    }

    /// Starts the task of invite `generation`, cancelling the one before it.
    fn begin(self, generation: u64) {
        let task = self.owner.run(|| spawn(invite(self, generation)));
        if let Some(old) = self.task.replace(Some(task)) {
            old.cancel();
        }
    }

    fn report(self, generation: u64, phase: InvitePhase, command: Option<InviteCommand>) {
        self.dialog.update(|d| d.update(generation, phase, command));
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
    fn paired(self, worker: &PairedWorker) {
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
        self.dialog.update(|d| d.paired(worker.name.clone()));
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

/// Binds the deck transport (relay setting, deck key) and its pairing server.
async fn bind(pairing: Pairing) -> Result<(Rc<Endpoint>, Server), String> {
    let files = pairing
        .files
        .get()
        .ok_or_else(|| "deck.data_dir".to_owned())?;
    let net = Rc::new(DeckNet::bind(files.clone()).await?);
    let save: Save = Box::new(move |w: &PairedWorker| save_worker(&files, w));
    let trusting = net.clone();
    let heard: Heard = Box::new(move |w: &PairedWorker| {
        trusting.workers_changed();
        pairing.paired(w);
    });
    let (server, invites) = PairingServer::new(host_name(), save, heard);
    Ok((Rc::new(Endpoint { invites, net }), server))
}

/// Invite `generation`: make it, wait for the deck's contact, show its code, end it after
/// `INVITE_TTL` (rules 1–3).
async fn invite(pairing: Pairing, generation: u64) {
    let endpoint = match endpoint(pairing).await {
        Ok(endpoint) => endpoint,
        Err(code) => return pairing.report(generation, InvitePhase::Ended(code), None),
    };
    let secret = match random_secret() {
        Ok(secret) => secret,
        Err(code) => {
            tracing::warn!(kind = %code.kind(), "no pairing secret");
            let phase = InvitePhase::Ended("pair.rng".to_owned());
            return pairing.report(generation, phase, None);
        }
    };
    if let Err(gone) = endpoint.invites.set(PendingInvite::new(secret)).await {
        return pairing.report(generation, ended(gone), None);
    }
    pairing.report(generation, InvitePhase::Registering, None);
    let ttl = timer(INVITE_TTL);
    tokio::pin!(ttl);
    tokio::select! {
        contact = endpoint.net.contact() => {
            let change = match contact {
                Ok(contact) => InviteChange::Registered(contact),
                Err(code) => InviteChange::RelayFailed(code),
            };
            let (phase, command) = match endpoint.invites.change(change).await {
                Ok(Some(i)) => (i.phase().clone(), i.command().map(InviteCommand)),
                Ok(None) => (InvitePhase::Registering, None),
                Err(gone) => return pairing.report(generation, ended(gone), None),
            };
            pairing.report(generation, phase, command);
            (&mut ttl).await;
        }
        () = &mut ttl => {}
    }
    match endpoint.invites.change(InviteChange::Expire).await {
        Ok(Some(i)) => pairing.report(generation, i.phase().clone(), None),
        Ok(None) => {}
        Err(gone) => pairing.report(generation, ended(gone), None),
    }
}

/// The phase an invite ends in once its owner, the serving task, ended.
fn ended(gone: PairingGone) -> InvitePhase {
    tracing::warn!(code = gone.code(), "invite owner gone");
    InvitePhase::Ended(gone.code().to_owned())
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

/// Adds `worker` to the saved worker list, replacing its line (rule 9). Sync file I/O on
/// the engine thread: one tiny write per pairing; the deck holds the `deck/` lock.
fn save_worker(files: &DeckFiles, worker: &PairedWorker) -> Result<(), String> {
    files
        .add_worker(worker)
        .map_err(|_| "deck.workers_write".to_owned())
}
