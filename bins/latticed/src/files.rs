//! The worker-files owner: one thread owns `worker/config.toml` and the writes of
//! `worker/decks` (specs/10-settings.md, rule 34; specs/01-pairing.md, rule 13 and Files).
//!
//! `.rules/architecture.md` › Ownership: the thread reaches the [`ConfigStore`] and the
//! [`DecksFile`] through `&mut`. Everyone else holds a [`WorkerFiles`] handle: it sends a
//! command on a bounded queue (a full queue makes the caller wait) and waits for a oneshot
//! reply. The thread runs one command at a time, in queue order, so writes are serialized.
//! The sync file I/O runs on this thread, never on the async workers. Once the thread ended,
//! every call fails at once; none waits forever. [`OwnerEnded`] tells `serve` that it ended
//! (a panic included), and `latticed` then exits (specs/10-settings.md, rule 34).

use std::path::Path;

use lattice_control::{ConfigError, Reply, Request, Resolved};
use lattice_files::DirLock;
use lattice_key::NodeId;
use lattice_sync_proto::HostPort;
use lattice_worker::DecksFile;
use tokio::sync::{mpsc, oneshot, watch};

use crate::config::{CONFIG_POLL, ConfigStore};

/// Commands queued for the owner. TBD: the spec sets no bound; is 16 right?
const FILES_QUEUE: usize = 16;

/// One request to the owner, with its reply.
#[derive(Debug)]
enum Cmd {
    /// A config request of the control socket (specs/11-control-socket.md, Messages).
    Control {
        req: Request,
        reply: oneshot::Sender<Reply>,
    },
    /// Reread `config.toml` (specs/10-settings.md, rule 35).
    Reload { reply: oneshot::Sender<()> },
    /// Write the relay id pin (specs/10-settings.md, rule 39).
    Pin {
        at: HostPort,
        id: NodeId,
        reply: oneshot::Sender<Result<bool, ConfigError>>,
    },
    /// Add a paired deck to `worker/decks` (specs/01-pairing.md, rule 11).
    AddDeck {
        deck: NodeId,
        name: String,
        reply: oneshot::Sender<std::io::Result<()>>,
    },
}

/// A handle to the worker-files owner. Cheap to clone.
#[derive(Debug, Clone)]
pub(crate) struct WorkerFiles {
    cmds: mpsc::Sender<Cmd>,
    /// The resolved config, published by the owner.
    resolved: watch::Receiver<Resolved>,
}

impl WorkerFiles {
    /// Starts the owner thread with `config` and `decks`. The [`OwnerEnded`] resolves once
    /// that thread ended.
    ///
    /// # Errors
    ///
    /// The thread could not be spawned.
    pub(crate) fn start(
        config: ConfigStore,
        decks: DecksFile,
    ) -> std::io::Result<(Self, OwnerEnded)> {
        let resolved = config.subscribe();
        let (cmds, queue) = mpsc::channel(FILES_QUEUE);
        let owner = Owner { config, decks };
        let ended = spawn_owner(move || owner.run(queue))?;
        Ok((Self { cmds, resolved }, ended))
    }

    /// The resolved config now.
    pub(crate) fn current(&self) -> Resolved {
        self.resolved.borrow().clone()
    }

    /// Notified on each later change of the resolved config.
    pub(crate) fn subscribe(&self) -> watch::Receiver<Resolved> {
        let mut rx = self.resolved.clone();
        rx.mark_unchanged();
        rx
    }

    /// Answers a config request; `None` once the owner ended (the CLI then reports
    /// `worker.busy`).
    pub(crate) async fn control(&self, req: Request) -> Option<Reply> {
        self.ask(|reply| Cmd::Control { req, reply }).await
    }

    /// Rereads `config.toml` when it changed; `false` once the owner ended.
    pub(crate) async fn reload(&self) -> bool {
        self.ask(|reply| Cmd::Reload { reply }).await.is_some()
    }

    /// Writes the first-contact pin ([`ConfigStore::pin_first_contact`]); `None` once the
    /// owner ended.
    pub(crate) async fn pin_first_contact(
        &self,
        at: HostPort,
        id: NodeId,
    ) -> Option<Result<bool, ConfigError>> {
        self.ask(|reply| Cmd::Pin { at, id, reply }).await
    }

    /// Adds `deck` named `name` to `worker/decks` ([`DecksFile::add`]).
    ///
    /// # Errors
    ///
    /// The write failed, or `BrokenPipe` once the owner ended.
    pub(crate) async fn add_deck(&self, deck: NodeId, name: String) -> std::io::Result<()> {
        let gone =
            || std::io::Error::new(std::io::ErrorKind::BrokenPipe, "worker files owner ended");
        let added = self.ask(|reply| Cmd::AddDeck { deck, name, reply });
        added.await.ok_or_else(gone)?
    }

    /// Sends one command and waits for its reply; `None` when the owner ended before or
    /// while it ran the command.
    async fn ask<T>(&self, cmd: impl FnOnce(oneshot::Sender<T>) -> Cmd) -> Option<T> {
        let (reply, answer) = oneshot::channel();
        self.cmds.send(cmd(reply)).await.ok()?;
        answer.await.ok()
    }
}

/// Resolves once the owner thread ended, by a panic or because every handle is gone.
#[derive(Debug)]
pub(crate) struct OwnerEnded(oneshot::Receiver<()>);

impl OwnerEnded {
    /// Waits for the end of the owner thread.
    pub(crate) async fn wait(self) {
        // Never sent: the thread drops the sender when it ends, unwinding included.
        drop(self.0.await);
    }
}

/// Runs `run` on the owner thread; the returned [`OwnerEnded`] resolves when it ends.
fn spawn_owner(run: impl FnOnce() + Send + 'static) -> std::io::Result<OwnerEnded> {
    let (alive, ended) = oneshot::channel::<()>();
    std::thread::Builder::new()
        .name("worker-files".to_owned())
        .spawn(move || {
            // Dropped when the thread ends, a panic included.
            let _alive = alive;
            run();
        })?;
    Ok(OwnerEnded(ended))
}

/// Removes the temporary files a crashed writer left in `worker/` and `worker/packages/`
/// (specs/01-pairing.md, Files). `lock` holds `worker/`. A failure is logged: a leftover only
/// takes one temporary name.
pub(crate) fn remove_leftovers(lock: &DirLock, worker: &Path) {
    for dir in [worker.to_owned(), worker.join("packages")] {
        match lock.remove_stale_tmp(&dir) {
            Ok(0) => {}
            Ok(removed) => {
                tracing::info!(removed, dir = %dir.display(), "stale temporary files removed")
            }
            Err(e) => {
                tracing::warn!(error = %e, dir = %dir.display(), "stale temporary files kept")
            }
        }
    }
}

/// Polls the config file and applies valid changes (specs/10-settings.md, rule 35). Returns
/// once the owner ended.
pub(crate) async fn watch_config(files: WorkerFiles) {
    loop {
        tokio::time::sleep(CONFIG_POLL).await;
        if !files.reload().await {
            tracing::error!("worker files owner ended; config no longer followed");
            return;
        }
    }
}

/// The state the owner thread reaches through `&mut`.
struct Owner {
    config: ConfigStore,
    decks: DecksFile,
}

impl Owner {
    /// Runs commands in queue order until every handle is gone.
    fn run(mut self, mut queue: mpsc::Receiver<Cmd>) {
        while let Some(cmd) = queue.blocking_recv() {
            self.on(cmd);
        }
    }

    fn on(&mut self, cmd: Cmd) {
        // A failed send: the caller stopped waiting (its task ended); the write stands.
        let answered = match cmd {
            Cmd::Control { req, reply } => reply.send(self.config.handle(req)).is_ok(),
            Cmd::Reload { reply } => {
                self.config.reload();
                reply.send(()).is_ok()
            }
            Cmd::Pin { at, id, reply } => {
                reply.send(self.config.pin_first_contact(&at, id)).is_ok()
            }
            Cmd::AddDeck { deck, name, reply } => reply.send(self.decks.add(deck, &name)).is_ok(),
        };
        if !answered {
            tracing::debug!("worker files caller gone before the answer");
        }
    }
}

#[cfg(test)]
mod tests;
