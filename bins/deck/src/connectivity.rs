//! The connectivity owner: one task on the NSH engine thread owns the deck's Connectivity
//! settings as applied (specs/features/settings.md, rules 24–25; architecture.md › Ownership: no
//! locks). The deck has no relay setting and no relay Status block (D66).
//!
//! Views reach it only through its bounded queue ([`ConnTx`]); it writes the signals in
//! [`ConnShared`]. Its state is [`core::ConnCore`], sans-IO; this shell runs the core's
//! effects: file writes on the blocking pool, then the deck transport ([`DeckNet`]) once it
//! is bound.

pub(crate) mod core;
mod queue;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::rc::Rc;

use lattice_deck_core::{DeckFiles, DeckSettings, Setting};
use nsh_core::prelude::*;
use tokio::sync::{mpsc, watch};

use self::core::{ConnCore, Effect, NetState};
use crate::net::DeckNet;
use crate::pairing::Ready;
use crate::settings::model::{FieldError, Key, RowErrors};

pub(crate) use self::core::ConnCmd;
pub(crate) use queue::ConnTx;

/// Commands the queue holds. Each is one user action; 32 is far above any typing rate.
pub(crate) const CONN_QUEUE: usize = 32;

/// Signals the owner writes and the Settings tab reads. `Copy`.
#[derive(Clone, Copy)]
pub(crate) struct ConnShared {
    /// The settings as last read from `deck/settings.toml`.
    pub(crate) settings: Signal<DeckSettings>,
    /// Each row's last error (rule 25).
    pub(crate) errors: Signal<RowErrors>,
}

impl ConnShared {
    /// Fresh signals: the settings in `files`, no error.
    pub(crate) fn new(files: Option<&DeckFiles>) -> Self {
        Self {
            settings: signal(files.map(DeckFiles::settings).unwrap_or_default()),
            errors: signal(RowErrors::default()),
        }
    }
}

/// Starts the owner over `files` and the deck transport once bound. Without a data dir
/// nothing runs, and nothing is written.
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

/// The owner's I/O around its core. Single owner: only [`run`] reaches it.
struct Conn {
    core: ConnCore,
    shared: ConnShared,
    files: DeckFiles,
    /// The deck transport, once bound.
    net: Option<Rc<DeckNet>>,
}

async fn run(
    mut conn: Conn,
    mut endpoint: watch::Receiver<Ready>,
    mut cmds: mpsc::Receiver<ConnCmd>,
) {
    loop {
        tokio::select! {
            ready = bound(&mut endpoint), if conn.binding() => conn.bound(ready).await,
            cmd = cmds.recv() => if conn.on_cmd(cmd).await.is_none() { return },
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
        let conn = Self {
            core: ConnCore::new(files.settings()),
            shared,
            files,
            net: None,
        };
        conn.publish();
        conn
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
        let direct = net.bound_direct();
        self.net = Some(net);
        let effects = self.core.bound(direct);
        self.drive(effects).await;
    }

    /// One command; `None` once every sender is gone.
    async fn on_cmd(&mut self, cmd: Option<ConnCmd>) -> Option<()> {
        let effects = self.core.on_cmd(cmd?);
        self.drive(effects).await;
        Some(())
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
                let Setting::Direct(_) = value;
                let done = on_disk(&self.files, move |f| f.write_setting(scope, &value)).await;
                self.core.written(Key::Direct, done)
            }
            Effect::SetDirect(on) => {
                if let Some(net) = &self.net {
                    net.set_direct(on).await;
                }
                Vec::new()
            }
        }
    }

    /// The settings and the errors now.
    fn publish(&self) {
        let settings = self.core.settings();
        if self.shared.settings.with_untracked(|s| s != settings) {
            self.shared.settings.set(settings.clone());
        }
        let errors = self.core.errors();
        if self.shared.errors.get_untracked() != errors {
            self.shared.errors.set(errors);
        }
    }
}
