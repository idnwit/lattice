//! The connectivity owner: one task on the NSH engine thread owns the deck's Connectivity
//! settings as applied, the home registration ([`HomeTracker`]) and `Test relay`
//! ([`RelayTest`]) (specs/10-settings.md, rules 29–31; specs/02-connectivity.md, rules
//! 20a, 25–28; architecture.md › Ownership: no locks).
//!
//! Views reach it only through its bounded queue ([`ConnTx`]); it writes the signals in
//! [`ConnShared`]. It:
//! - writes an editor value to `deck/settings.toml` ([`DeckFiles::write_setting`]), then
//!   applies a changed resolved `relay` or `direct` live through [`DeckNet`];
//! - feeds the tracker from the link's home watch, and pins the home relay on its first
//!   `REG_OK` (rule 31);
//! - runs `Test relay` in a task of its own and stamps the result;
//! - redraws the Status block every [`TICK`], for `Ns ago`.

use std::net::SocketAddr;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lattice_deck_core::{
    Bind, DeckFiles, DeckRelay, DeckSettings, HomeReport, HomeTracker, RelayTest, Scope, Setting,
    StatusBlock, StatusInput, status_block,
};
use lattice_key::NodeId;
use lattice_link::{Registration, RelayStatus};
use nsh_core::prelude::*;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, watch};

use crate::net::DeckNet;
use crate::pairing::Ready;
use crate::settings::model::{FieldError, Key, relay_input, reset};

/// Commands the queue holds. Each is one user action; 32 is far above any typing rate.
pub(crate) const CONN_QUEUE: usize = 32;
/// The Status block redraws this often, for `Last keepalive` `Ns ago` (02-connectivity.md,
/// rule 25; proposed).
pub(crate) const TICK: Duration = Duration::from_secs(1);
/// Seconds in a day, for the `at 10:14:02` stamp.
const DAY_SECS: u64 = 86_400;

/// What the owner does next.
#[derive(Debug)]
pub(crate) enum ConnCmd {
    /// Enter in the Home relay field of `scope`: the text as typed.
    Relay(Scope, String),
    /// The direct switch of `scope`.
    Direct(Scope, bool),
    /// `↺` on `key` in `scope`.
    Reset(Scope, Key),
    /// `Test relay`.
    Test,
    /// `Re-pin` on the current relay.
    Repin,
    /// The running test ended: its RTT or failure code.
    Tested(Result<Duration, String>),
}

/// Signals the owner writes and the Settings tab reads. `Copy`.
#[derive(Clone, Copy)]
pub(crate) struct ConnShared {
    /// The settings as last read from `deck/settings.toml`.
    pub(crate) settings: Signal<DeckSettings>,
    /// Why the last Home relay input or write was not stored (rule 25).
    pub(crate) error: Signal<Option<FieldError>>,
    /// The Status block; `None` until the owner runs (no data dir: never).
    pub(crate) block: Signal<Option<StatusBlock>>,
}

impl ConnShared {
    /// Fresh signals: the settings in `files`, no error, no block yet.
    pub(crate) fn new(files: Option<&DeckFiles>) -> Self {
        Self {
            settings: signal(files.map(DeckFiles::settings).unwrap_or_default()),
            error: signal(None),
            block: signal(None),
        }
    }
}

/// The views' end of the queue. `Clone`.
#[derive(Clone)]
pub(crate) struct ConnTx {
    tx: mpsc::Sender<ConnCmd>,
    /// The deck root's owner: a send that waits for room runs under it.
    owner: Owner,
}

impl ConnTx {
    /// Sends `cmd` now, or from a task that waits for room: a user action is never lost.
    /// Once the owner ended (no data dir), the command is dropped.
    pub(crate) fn send(&self, cmd: ConnCmd) {
        match self.tx.try_send(cmd) {
            Ok(()) => {}
            Err(TrySendError::Full(cmd)) => {
                let tx = self.tx.clone();
                self.owner.run(|| {
                    spawn(async move {
                        // Err: the owner ended; nothing applies the command any more.
                        drop(tx.send(cmd).await);
                    });
                });
            }
            Err(TrySendError::Closed(_)) => {
                tracing::debug!("connectivity owner gone; command dropped");
            }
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
    let owner = Owner::current();
    if let Some(files) = files {
        let back = tx.clone();
        spawn(async move { run(Conn::new(shared, files, back), endpoint, rx).await });
    }
    ConnTx { tx, owner }
}

/// The tracker report of one home status: report, RTT sample, and whether it carries an
/// answer newer than `last_ack` (rule 25, Last keepalive).
pub(crate) fn home_report(
    status: &RelayStatus,
    last_ack: Option<Duration>,
) -> (HomeReport, Option<Duration>, bool) {
    let report = match status.registration() {
        Registration::Registering => HomeReport::Registering,
        Registration::Registered { .. } => HomeReport::Registered,
        Registration::Failed(e) => HomeReport::Failed(e.code()),
    };
    let acked = status.last_ack().is_some() && status.last_ack() != last_ack;
    (report, status.rtt(), acked)
}

/// `10:14:02`: the time of day of `since_epoch`, UTC.
///
/// TBD: rule 28 shows the result time; local time needs a time-zone source the deck does
/// not have. Is UTC right, or which crate gives local time?
pub(crate) fn clock(since_epoch: Duration) -> String {
    let secs = since_epoch.as_secs() % DAY_SECS;
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

/// The owner's state. Single owner: only [`run`] reaches it.
struct Conn {
    shared: ConnShared,
    files: DeckFiles,
    /// The deck transport; `None` before the bind, or when it failed.
    net: Option<Rc<DeckNet>>,
    /// The code of a failed bind.
    bind_error: Option<String>,
    /// The settings as applied.
    settings: DeckSettings,
    home: HomeTracker,
    test: RelayTest,
    /// The address the link registers the home relay at.
    resolved: Option<SocketAddr>,
    /// The link's last answer time the tracker saw.
    last_ack: Option<Duration>,
    /// `<ip>:<port>` with relay `none`.
    contact: Option<SocketAddr>,
    node: Option<NodeId>,
    /// The link's home status; `None` without a link.
    home_rx: Option<watch::Receiver<Option<RelayStatus>>>,
    /// The monotonic clock's zero.
    start: Instant,
    /// For the test task's result.
    back: mpsc::Sender<ConnCmd>,
}

async fn run(mut conn: Conn, endpoint: watch::Receiver<Ready>, mut cmds: mpsc::Receiver<ConnCmd>) {
    conn.bound(bound(endpoint).await);
    let tick = timer(TICK);
    tokio::pin!(tick);
    loop {
        tokio::select! {
            cmd = cmds.recv() => if conn.on_cmd(cmd).await.is_none() { return },
            changed = home_changed(&mut conn.home_rx) => conn.on_home(changed),
            () = &mut tick => tick.set(conn.tick()),
        }
    }
}

/// The deck transport once bound, or the code of its failed bind.
async fn bound(mut endpoint: watch::Receiver<Ready>) -> Result<Rc<DeckNet>, String> {
    let gone = || "deck.pairing_endpoint".to_owned();
    let ready = endpoint
        .wait_for(Option::is_some)
        .await
        .map_err(|_| gone())?;
    let ready = ready.clone().ok_or_else(gone)?;
    ready
        .map(|endpoint| endpoint.net.clone())
        .inspect_err(|code| {
            tracing::warn!(code, "no deck transport: settings apply on the next start");
        })
}

/// The next change of the home watch; never without one. False once the link is gone.
async fn home_changed(rx: &mut Option<watch::Receiver<Option<RelayStatus>>>) -> bool {
    match rx {
        Some(rx) => rx.changed().await.is_ok(),
        None => std::future::pending().await,
    }
}

impl Conn {
    fn new(shared: ConnShared, files: DeckFiles, back: mpsc::Sender<ConnCmd>) -> Self {
        let settings = files.settings();
        let start = Instant::now();
        let conn = Self {
            shared,
            home: HomeTracker::new(Duration::ZERO, settings.relay().clone(), settings.home_id()),
            node: files.node_key().ok().map(|k| k.node_id()),
            files,
            net: None,
            bind_error: None,
            settings,
            test: RelayTest::default(),
            resolved: None,
            last_ack: None,
            contact: None,
            home_rx: None,
            start,
            back,
        };
        conn.publish();
        conn
    }

    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    /// The transport is bound (or not): read what the link applied at bind.
    fn bound(&mut self, net: Result<Rc<DeckNet>, String>) {
        match net {
            Ok(net) => {
                let rx = net.link().home();
                self.resolved = rx.borrow().map(|s| s.relay());
                self.home_rx = Some(rx);
                self.contact = net.direct_contact();
                self.net = Some(net);
            }
            Err(code) => self.bind_error = Some(code),
        }
        self.publish();
    }

    /// One command; `None` once every sender is gone.
    async fn on_cmd(&mut self, cmd: Option<ConnCmd>) -> Option<()> {
        match cmd? {
            ConnCmd::Relay(scope, text) => match relay_input(&text) {
                Ok(relay) => self.write(scope, Setting::Relay(relay)).await,
                Err(e) => self.refused(e),
            },
            ConnCmd::Direct(scope, on) => self.write(scope, Setting::Direct(on)).await,
            ConnCmd::Reset(scope, key) => {
                let value = reset(&self.settings, scope, key);
                self.write(scope, value).await;
            }
            ConnCmd::Test => self.start_test(),
            ConnCmd::Repin => self.repin().await,
            ConnCmd::Tested(result) => self.tested(result),
        }
        Some(())
    }

    /// An input or write not stored (rule 25): the previous value stays in effect.
    fn refused(&mut self, e: FieldError) {
        tracing::info!(code = e.shown().0, "setting not stored");
        self.shared.error.set(Some(e));
    }

    /// Writes `value` to `scope` (rule 29c), then applies what changed.
    async fn write(&mut self, scope: Scope, value: Setting) {
        if let Err(e) = self.files.write_setting(scope, &value) {
            tracing::warn!(kind = %e.kind(), "setting not written");
            return self.refused(FieldError::of_write(&e));
        }
        self.shared.error.set(None);
        self.reload().await;
    }

    /// Rereads the file and applies a changed resolved `relay` or `direct` live (rule 29a).
    async fn reload(&mut self) {
        let new = self.files.settings();
        let old = std::mem::replace(&mut self.settings, new.clone());
        self.shared.settings.set(new);
        // A pin alone moves no registration: it is written on first contact (rule 31).
        if old.relay() != self.settings.relay() {
            self.apply_relay().await;
        }
        if old.direct() != self.settings.direct()
            && let Some(net) = &self.net
        {
            net.set_direct(self.settings.direct()).await;
        }
        self.publish();
    }

    /// The home relay changed, or re-pinned: register there at once (rule 20a).
    async fn apply_relay(&mut self) {
        let now = self.now();
        let (relay, id) = (self.settings.relay().clone(), self.settings.home_id());
        self.home.relay_changed(now, relay, id);
        self.last_ack = None;
        let Some(net) = self.net.clone() else {
            return;
        };
        match net.set_relay(&self.settings).await {
            Ok(addr) => self.resolved = addr,
            Err(code) => {
                self.resolved = None;
                self.home.report(now, HomeReport::Failed(code), None, false);
            }
        }
        self.contact = net.direct_contact();
    }

    /// A new home status: feed the tracker, pin on the first `REG_OK` (rule 31).
    fn on_home(&mut self, alive: bool) {
        if !alive {
            self.home_rx = None;
            return;
        }
        let status = self.home_rx.as_mut().and_then(|rx| *rx.borrow_and_update());
        // `None`: no home relay; another address: the status of a relay left behind.
        let Some(status) = status.filter(|s| Some(s.relay()) == self.resolved) else {
            return;
        };
        let (report, rtt, acked) = home_report(&status, self.last_ack);
        self.last_ack = status.last_ack();
        self.home.report(self.now(), report, rtt, acked);
        self.pin(&status);
        self.publish();
    }

    /// Pins the home relay on its first contact, if it is not pinned (rule 31).
    fn pin(&mut self, status: &RelayStatus) {
        let (Some(net), DeckRelay::Relay { at, .. }) = (&self.net, self.settings.relay()) else {
            return;
        };
        let registered = matches!(status.registration(), Registration::Registered { .. });
        if registered && net.keep_home_pin(at, status.relay_id()) {
            self.settings = self.files.settings();
            self.shared.settings.set(self.settings.clone());
        }
    }

    /// `Re-pin` (rule 31): removes the current relay's pin; the home registers again,
    /// unpinned, and its next contact pins again.
    async fn repin(&mut self) {
        let DeckRelay::Relay { at, .. } = self.settings.relay() else {
            return;
        };
        if self.settings.pin(at).is_none() {
            return;
        }
        if let Err(e) = self.files.remove_relay_pin(at) {
            tracing::warn!(kind = %e.kind(), code = "settings.write", "relay id pin not removed");
            return;
        }
        tracing::info!(relay = %at, "relay id pin removed: re-pin");
        self.settings = self.files.settings();
        self.shared.settings.set(self.settings.clone());
        self.apply_relay().await;
        self.publish();
    }

    /// `Test relay` (rule 28): one at a time, only with a home relay.
    fn start_test(&mut self) {
        let Some(net) = self.net.clone() else {
            return;
        };
        if *self.settings.relay() == DeckRelay::None || !self.test.start() {
            return;
        }
        let back = self.back.clone();
        spawn(async move {
            let result = net.link().test_home().await;
            let result = result.map_err(|e| e.code().to_owned());
            // Err: the owner ended; nobody shows the result.
            drop(back.send(ConnCmd::Tested(result)).await);
        });
        self.publish();
    }

    fn tested(&mut self, result: Result<Duration, String>) {
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        self.test.finish(result, clock(wall));
        self.publish();
    }

    /// Redraws for `Ns ago`; the contact may have moved with the network. The next tick.
    fn tick(&mut self) -> Delay {
        if *self.settings.relay() == DeckRelay::None {
            self.contact = self.net.as_ref().and_then(|n| n.direct_contact());
        }
        self.publish();
        timer(TICK)
    }

    /// The Status block now.
    fn publish(&self) {
        let Some(node) = self.node else {
            return;
        };
        let block = status_block(&StatusInput {
            home: &self.home,
            direct: self.settings.direct(),
            node,
            contact: self.contact,
            test: &self.test,
            now: self.now(),
            bind: match (&self.net, &self.bind_error) {
                (Some(_), _) => Bind::Bound,
                (None, Some(code)) => Bind::Failed(code),
                (None, None) => Bind::Binding,
            },
        });
        self.shared.block.set(Some(block));
    }
}

#[cfg(test)]
mod tests;
