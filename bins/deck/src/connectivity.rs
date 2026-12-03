//! The connectivity owner: one task on the NSH engine thread owns the deck's Connectivity
//! settings as applied, the home registration and `Test relay` (specs/10-settings.md, rules
//! 29–31; specs/02-connectivity.md, rules 20a, 25–28; architecture.md › Ownership: no
//! locks).
//!
//! Views reach it only through its bounded queue ([`ConnTx`]); it writes the signals in
//! [`ConnShared`]. Its state is [`core::ConnCore`], sans-IO; this shell runs the core's
//! effects: file writes on the blocking pool, the home relay's lookup in a task of its own,
//! then the deck transport ([`DeckNet`]) once it is bound. It also feeds the core the
//! link's home watch, the test result, and a tick every [`TICK`] (`Ns ago`, the retry of
//! an unresolved relay).

pub(crate) mod core;
mod queue;
mod report;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lattice_deck_core::{DeckFiles, DeckRelay, DeckSettings, Setting, StatusBlock};
use lattice_link::RelayStatus;
use lattice_sync_proto::HostPort;
use nsh_core::prelude::*;
use tokio::sync::{mpsc, oneshot, watch};

use self::core::{Bound, ConnCore, Effect, NetState, clock};
use crate::net::DeckNet;
use crate::pairing::Ready;
use crate::settings::model::{FieldError, Key, RowErrors};

pub(crate) use self::core::ConnCmd;
pub(crate) use queue::ConnTx;

/// Commands the queue holds. Each is one user action; 32 is far above any typing rate.
pub(crate) const CONN_QUEUE: usize = 32;
/// The Status block redraws this often, for `Last keepalive` `Ns ago` (02-connectivity.md,
/// rule 25; proposed).
pub(crate) const TICK: Duration = Duration::from_secs(1);

/// Signals the owner writes and the Settings tab reads. `Copy`.
#[derive(Clone, Copy)]
pub(crate) struct ConnShared {
    /// The settings as last read from `deck/settings.toml`.
    pub(crate) settings: Signal<DeckSettings>,
    /// Each row's last error (rule 25).
    pub(crate) errors: Signal<RowErrors>,
    /// The Status block; `None` until the owner runs (no data dir: never).
    pub(crate) block: Signal<Option<StatusBlock>>,
}

impl ConnShared {
    /// Fresh signals: the settings in `files`, no error, no block yet.
    pub(crate) fn new(files: Option<&DeckFiles>) -> Self {
        Self {
            settings: signal(files.map(DeckFiles::settings).unwrap_or_default()),
            errors: signal(RowErrors::default()),
            block: signal(None),
        }
    }
}

/// Starts the owner over `files` and the deck transport once bound. Without a data dir
/// nothing runs: the page shows no status, and nothing is written.
pub(crate) fn start(
    shared: ConnShared,
    files: Option<DeckFiles>,
    endpoint: watch::Receiver<Ready>,
) -> ConnTx {
    let (tx, rx) = mpsc::channel(CONN_QUEUE);
    if let Some(files) = files {
        spawn(async move { run(Conn::new(shared, files), endpoint, rx).await });
    }
    ConnTx::new(tx)
}

/// Resolves a home relay's `host:port`: [`crate::net::resolve_relay`], or a test's.
type Resolver = fn(HostPort) -> Pin<Box<dyn Future<Output = Option<SocketAddr>> + Send>>;

/// The owner's I/O around its core. Single owner: only [`run`] reaches it.
struct Conn {
    core: ConnCore,
    shared: ConnShared,
    files: DeckFiles,
    /// The deck transport, once bound.
    net: Option<Rc<DeckNet>>,
    /// The link's home status; `None` without a link.
    home_rx: Option<watch::Receiver<Option<RelayStatus>>>,
    /// The running test's result.
    test_rx: Option<oneshot::Receiver<Result<Duration, String>>>,
    /// The monotonic clock's zero.
    start: Instant,
    /// Resolves the home relay.
    resolve: Resolver,
    /// The home relay being resolved, in a task of its own.
    resolving: Option<Resolving>,
}

/// A lookup of the home relay of `settings`. Dropped, it stops: a newer relay replaced it.
struct Resolving {
    settings: DeckSettings,
    task: tokio::task::JoinHandle<Option<SocketAddr>>,
}

impl Drop for Resolving {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn run(
    mut conn: Conn,
    mut endpoint: watch::Receiver<Ready>,
    mut cmds: mpsc::Receiver<ConnCmd>,
) {
    let tick = timer(TICK);
    tokio::pin!(tick);
    loop {
        tokio::select! {
            ready = bound(&mut endpoint), if conn.binding() => conn.bound(ready).await,
            cmd = cmds.recv() => if conn.on_cmd(cmd).await.is_none() { return },
            changed = home_changed(&mut conn.home_rx) => conn.on_home(changed).await,
            result = tested(&mut conn.test_rx) => conn.tested(result),
            (settings, addr) = resolved(&mut conn.resolving) => conn.resolved(settings, addr).await,
            () = &mut tick => tick.set(conn.tick().await),
        }
    }
}

/// The deck transport once bound, or the code of its failed bind.
async fn bound(endpoint: &mut watch::Receiver<Ready>) -> Result<Rc<DeckNet>, String> {
    let gone = || "deck.pairing_endpoint".to_owned();
    let ready = endpoint
        .wait_for(Option::is_some)
        .await
        .map_err(|_| gone())?;
    let ready = ready.clone().ok_or_else(gone)?;
    ready.map(|endpoint| endpoint.net.clone())
}

/// The next change of the home watch; never without one. False once the link is gone.
async fn home_changed(rx: &mut Option<watch::Receiver<Option<RelayStatus>>>) -> bool {
    match rx {
        Some(rx) => rx.changed().await.is_ok(),
        None => std::future::pending().await,
    }
}

/// The running test's result; never without one.
async fn tested(
    rx: &mut Option<oneshot::Receiver<Result<Duration, String>>>,
) -> Result<Duration, String> {
    let Some(pending) = rx.as_mut() else {
        return std::future::pending().await;
    };
    let result = pending
        .await
        .unwrap_or_else(|_| Err("transport.closed".to_owned()));
    *rx = None;
    result
}

/// The home relay as resolved, with the settings it was resolved for; never without a
/// lookup.
async fn resolved(slot: &mut Option<Resolving>) -> (DeckSettings, Option<SocketAddr>) {
    let Some(resolving) = slot.as_mut() else {
        return std::future::pending().await;
    };
    let addr = (&mut resolving.task).await.ok().flatten();
    let settings = slot.take().map(|r| r.settings.clone()).unwrap_or_default();
    (settings, addr)
}

/// Runs `job` on the blocking pool, then rereads the file there: the engine thread never
/// waits on the disk.
async fn on_disk(
    files: &DeckFiles,
    job: impl FnOnce(&DeckFiles) -> std::io::Result<()> + Send + 'static,
) -> Result<DeckSettings, FieldError> {
    let files = files.clone();
    let done = tokio::task::spawn_blocking(move || job(&files).map(|()| files.settings())).await;
    match done {
        Ok(Ok(settings)) => Ok(settings),
        Ok(Err(e)) => {
            tracing::warn!(kind = %e.kind(), "settings not written");
            Err(FieldError::of_write(&e))
        }
        Err(e) => {
            tracing::warn!(error = %e, "settings write task failed");
            Err(FieldError::Write)
        }
    }
}

impl Conn {
    fn new(shared: ConnShared, files: DeckFiles) -> Self {
        let node = files.node_key().ok().map(|k| k.node_id());
        let conn = Self {
            core: ConnCore::new(files.settings(), node, Duration::ZERO),
            shared,
            files,
            net: None,
            home_rx: None,
            test_rx: None,
            start: Instant::now(),
            resolve: |at| Box::pin(crate::net::resolve_relay(at)),
            resolving: None,
        };
        conn.publish();
        conn
    }

    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn binding(&self) -> bool {
        *self.core.net() == NetState::Binding
    }

    /// The transport is bound, or failed to: edits made meanwhile apply now.
    async fn bound(&mut self, ready: Result<Rc<DeckNet>, String>) {
        let net = match ready {
            Ok(net) => net,
            Err(code) => {
                tracing::warn!(code, "no deck transport: settings apply on the next start");
                self.core.bind_failed(code);
                return self.publish();
            }
        };
        let rx = net.link().home();
        let (relay, direct) = net.bound_with();
        let bound = Bound {
            relay,
            direct,
            resolved: rx.borrow().map(|s| s.relay()),
            contact: net.direct_contact(),
        };
        self.home_rx = Some(rx);
        self.net = Some(net);
        let effects = self.core.bound(bound, self.now());
        self.drive(effects).await;
    }

    /// One command; `None` once every sender is gone.
    async fn on_cmd(&mut self, cmd: Option<ConnCmd>) -> Option<()> {
        let effects = self.core.on_cmd(cmd?);
        self.drive(effects).await;
        Some(())
    }

    /// A new home status; the link's end drops the watch.
    async fn on_home(&mut self, alive: bool) {
        if !alive {
            self.home_rx = None;
            return;
        }
        let status = self.home_rx.as_mut().and_then(|rx| *rx.borrow_and_update());
        let effects = self.core.on_home(status, self.now());
        self.drive(effects).await;
    }

    fn tested(&mut self, result: Result<Duration, String>) {
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        self.core.tested(result, clock(wall));
        self.publish();
    }

    /// Redraws for `Ns ago`; the contact may have moved with the network. The next tick.
    async fn tick(&mut self) -> Delay {
        let contact = self.net.as_ref().and_then(|n| n.direct_contact());
        self.core.contact_moved(contact);
        let effects = self.core.tick(self.now());
        self.drive(effects).await;
        timer(TICK)
    }

    /// Runs `effects` in order, and the ones their results bring, then publishes.
    async fn drive(&mut self, effects: Vec<Effect>) {
        let mut line = VecDeque::from(effects);
        while let Some(effect) = line.pop_front() {
            line.extend(self.effect(effect).await);
        }
        self.publish();
    }

    async fn effect(&mut self, effect: Effect) -> Vec<Effect> {
        match effect {
            Effect::Write(scope, value) => {
                let key = match value {
                    Setting::Relay(_) => Key::Relay,
                    Setting::Direct(_) => Key::Direct,
                };
                let done = on_disk(&self.files, move |f| f.write_setting(scope, &value)).await;
                self.core.written(key, done, self.now())
            }
            Effect::AddPin(at, id) => {
                tracing::info!(relay = %at, relay_id = %id, "relay id pinned on first contact");
                let done = on_disk(&self.files, move |f| f.add_relay_pin(&at, id)).await;
                self.core.pinned(done);
                Vec::new()
            }
            Effect::RemovePin(at) => {
                tracing::info!(relay = %at, "relay id pin removed: re-pin");
                let done = on_disk(&self.files, move |f| f.remove_relay_pin(&at)).await;
                self.core.unpinned(done, self.now())
            }
            Effect::SetRelay(settings) => {
                match settings.relay() {
                    DeckRelay::Relay { at, .. } => {
                        let task = tokio::spawn((self.resolve)(at.clone()));
                        self.resolving = Some(Resolving { settings, task });
                    }
                    DeckRelay::None => {
                        self.resolving = None;
                        self.relay_set(&settings, None).await;
                    }
                }
                Vec::new()
            }
            Effect::SetDirect(on) => {
                if let Some(net) = &self.net {
                    net.set_direct(on).await;
                }
                Vec::new()
            }
            Effect::Test => {
                self.start_test();
                Vec::new()
            }
        }
    }

    /// The home relay of `settings` resolved to `addr`, or did not: the link moves there.
    async fn resolved(&mut self, settings: DeckSettings, addr: Option<SocketAddr>) {
        self.relay_set(&settings, addr).await;
        self.publish();
    }

    /// Moves the link's home registration to the relay of `settings` at `addr`.
    async fn relay_set(&mut self, settings: &DeckSettings, addr: Option<SocketAddr>) {
        if let Some(net) = self.net.clone() {
            let result = net.set_relay(settings, addr).await;
            self.core
                .relay_set(result, net.direct_contact(), self.now());
        }
    }

    /// Runs `Test relay` in a task of its own; the result comes back through `test_rx`.
    fn start_test(&mut self) {
        let Some(net) = self.net.clone() else {
            return;
        };
        let (tx, rx) = oneshot::channel();
        spawn(async move {
            let result = net.link().test_home().await;
            // Err: the owner ended; nobody shows the result.
            drop(tx.send(result.map_err(|e| e.code().to_owned())));
        });
        self.test_rx = Some(rx);
    }

    /// The settings, the errors and the Status block now.
    fn publish(&self) {
        let settings = self.core.settings();
        if self.shared.settings.with_untracked(|s| s != settings) {
            self.shared.settings.set(settings.clone());
        }
        let errors = self.core.errors();
        if self.shared.errors.get_untracked() != errors {
            self.shared.errors.set(errors);
        }
        self.shared.block.set(self.core.block(self.now()));
    }
}
