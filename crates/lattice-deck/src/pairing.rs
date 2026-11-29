//! The deck side of pairing behind the Add worker dialog (specs/01-pairing.md, Invite flow;
//! D53).
//!
//! One pairing endpoint per deck process: a QUIC socket on `0.0.0.0:0`, bound at start, that
//! serves pairing connections ([`serve_pairings`]) for the deck's whole life. It refuses
//! every connection while no invite is `Waiting` (rule 4). Each invite is a task: it puts a
//! new [`PendingInvite`] in the server (the old secret stops working at once), gives it the
//! deck's contact, and ends it after `INVITE_TTL`.
//!
//! The deck has no relay setting yet (ROADMAP M2.8), so it runs as relay `none`: its contact
//! is `Contact::Direct(<advertised ip>:<port>)`, and the invite is `Waiting` at once.
//! TBD: with a home relay, the invite stays `Registering` until `REG_OK`, and the contact is
//! the public address (specs/02-connectivity.md, rules 17–18). Should pairing and links then
//! share one transport, so the deck holds one registration per relay?
//!
//! The command holds the pairing secret: it goes to the dialog and the clipboard, never to
//! a log.

use std::net::{Ipv4Addr, SocketAddr};
use std::rc::Rc;

use lattice_deck_core::{
    DeckFiles, INVITE_TTL, InvitePhase, PAIR_TIMEOUT, PairedWorker, PairingServer, PendingInvite,
    RECONNECT_FIRST, WorkerList, random_secret, serve_pairings,
};
use lattice_quic::{QuicConfig, QuicTransport};
use lattice_sync_proto::Contact;
use nsh_core::prelude::*;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::watch;

use crate::data::host_name;
use crate::invite::{InviteCommand, InviteDialog};
use crate::link::Cmd;

/// Saves a paired worker; `Err` is a code.
type Save = Box<dyn Fn(&PairedWorker) -> Result<(), String>>;
/// Hears a pairing after its save.
type Heard = Box<dyn Fn(&PairedWorker)>;

/// The deck's pairing server and the port its endpoint listens on.
pub(crate) struct Endpoint {
    server: PairingServer<Save, Heard>,
    port: u16,
}

/// The endpoint once bound; `Err` holds the code when it could not be.
type Ready = Option<Result<Rc<Endpoint>, String>>;

/// What the pairing tasks read and write. `Copy`.
#[derive(Clone, Copy)]
pub(crate) struct Pairing {
    pub(crate) dialog: Signal<InviteDialog>,
    pub(crate) workers: Signal<WorkerList>,
    /// `<data dir>/deck`; `None` when it cannot be made.
    pub(crate) files: Stored<Option<DeckFiles>>,
    /// The link's command queue, told about the new worker.
    pub(crate) cmds: Stored<UnboundedSender<Cmd>>,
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
                let endpoint = match bind(self).await {
                    Ok(pair) => pair,
                    Err(code) => {
                        tracing::warn!(code, "no pairing endpoint");
                        ready.send_replace(Some(Err(code)));
                        return;
                    }
                };
                let (transport, endpoint) = endpoint;
                ready.send_replace(Some(Ok(endpoint.clone())));
                let sleep = || timer(PAIR_TIMEOUT);
                let e = serve_pairings(&transport, &endpoint.server, sleep).await;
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

    /// A worker paired (rule 9): reload the rail, then link to it after `RECONNECT_FIRST`.
    fn paired(self, worker: &PairedWorker) {
        tracing::info!(name = %worker.name, "worker paired from the deck");
        let list = self.files.with(|f| f.as_ref().map(DeckFiles::workers));
        if let Some(Ok(list)) = list {
            self.workers.set(list);
        }
        self.dialog.update(|d| d.paired(worker.name.clone()));
        let worker = worker.clone();
        self.owner.run(|| {
            spawn(async move {
                timer(RECONNECT_FIRST).await;
                let sent = self.cmds.with(|tx| tx.send(Cmd::Worker(worker)).is_ok());
                if !sent {
                    tracing::warn!("link task gone; the new worker links on the next start");
                }
            });
        });
    }
}

/// Binds the pairing endpoint with the deck key.
async fn bind(pairing: Pairing) -> Result<(QuicTransport, Rc<Endpoint>), String> {
    let files = pairing
        .files
        .get()
        .ok_or_else(|| "deck.data_dir".to_owned())?;
    let key = files.node_key().map_err(|_| "deck.key".to_owned())?;
    let bind = SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), 0);
    let transport = QuicTransport::bind(QuicConfig::direct_lan(key, bind))
        .await
        .map_err(|e| e.code().to_owned())?;
    let port = transport
        .local_addr()
        .map_err(|e| e.code().to_owned())?
        .port();
    let save: Save = Box::new(move |w: &PairedWorker| save_worker(&files, w));
    let heard: Heard = Box::new(move |w: &PairedWorker| pairing.paired(w));
    let server = PairingServer::new(host_name(), save, heard);
    Ok((transport, Rc::new(Endpoint { server, port })))
}

/// Invite `generation`: make it, show its code, end it after `INVITE_TTL` (rules 1–3).
async fn invite(pairing: Pairing, generation: u64) {
    let endpoint = match endpoint(pairing).await {
        Ok(endpoint) => endpoint,
        Err(code) => return pairing.report(generation, InvitePhase::Ended(code), None),
    };
    let made = make(pairing, &endpoint);
    let (phase, command) = match made {
        Ok(cmd) => (InvitePhase::Waiting, cmd),
        Err(code) => (InvitePhase::Ended(code), None),
    };
    pairing.report(generation, phase, command);
    timer(INVITE_TTL).await;
    let ended = endpoint.server.with_invite(|i| {
        i.expire();
        i.phase().clone()
    });
    if let Some(phase) = ended {
        pairing.report(generation, phase, None);
    }
}

/// A new invite in the server, with the deck's direct contact: the command to show.
fn make(pairing: Pairing, endpoint: &Endpoint) -> Result<Option<InviteCommand>, String> {
    let files = pairing
        .files
        .get()
        .ok_or_else(|| "deck.data_dir".to_owned())?;
    let deck = files
        .node_key()
        .map_err(|_| "deck.key".to_owned())?
        .node_id();
    let secret = random_secret().map_err(|_| "pair.rng".to_owned())?;
    let ip = lattice_quic::advertise_ip(None).map_err(|_| "pair.no_route".to_owned())?;
    let mut invite = PendingInvite::new(deck, secret);
    // Relay `none`: the contact is known at once (specs/02-connectivity.md, rule 18).
    invite.registered(Contact::Direct(SocketAddr::new(ip, endpoint.port)));
    let command = invite.command().map(InviteCommand);
    endpoint.server.set_invite(invite);
    Ok(command)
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
