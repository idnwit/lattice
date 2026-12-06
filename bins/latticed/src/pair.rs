//! `Pair` on the control socket: the worker side of pairing (specs/core/01-connectivity.md, rules 1–4;
//! D66).
//!
//! One task with one deadline, `PAIR_TIMEOUT`: wait for the transport, wait for this worker's
//! own contact, make a `pair-id` and a pair-key, open the pairing (it replaces the open one)
//! and answer with the connect info. The deck connects to this worker; the host serves it
//! ([`lattice_worker::serve_pairing`]). The connect info holds the pair-key: never logged.

use std::net::SocketAddr;
use std::sync::Arc;

use lattice_control::{RelayAddr, Reply};
use lattice_key::NodeId;
use lattice_link::{LinkHandle, Registration, RelayStatus};
use lattice_sync_proto::{ConnectInfo, Contact, HostPort, PAIR_TIMEOUT, PairId, PairKey};
use tokio::sync::watch;
use tokio::time::{Instant, timeout_at};

use crate::files::WorkerFiles;

/// What pairing needs from the running daemon; published once the transport is bound.
pub(crate) struct Pairing {
    /// This worker's NodeId.
    me: NodeId,
    /// The node's address and advertised IP.
    link: LinkHandle,
    /// The config, and the owner that writes the allowlist `worker/decks`.
    files: WorkerFiles,
    /// The home registration's status; `None` in direct mode.
    home: watch::Receiver<Option<RelayStatus>>,
    /// The pairing owner the host serves from.
    open: lattice_worker::Pairing,
}

/// The daemon's pairing state as the control socket sees it: `None` until bound.
pub(crate) type PairingSlot = watch::Receiver<Option<Arc<Pairing>>>;

/// Answers `Pair{name}`: `Connect{info}` or `Failed{code}`.
pub(crate) async fn pair(slot: PairingSlot, name: Option<String>) -> Reply {
    let deadline = Instant::now() + PAIR_TIMEOUT;
    match run(slot, name, deadline).await {
        Ok(reply) => reply,
        Err(code) => {
            tracing::info!(code, "pairing not opened");
            Reply::failed(code)
        }
    }
}

async fn run(
    mut slot: PairingSlot,
    name: Option<String>,
    deadline: Instant,
) -> Result<Reply, &'static str> {
    // The guard of `wait_for` is dropped at the end of this statement, before any await.
    let pairing = match timeout_at(deadline, slot.wait_for(Option::is_some)).await {
        Ok(Ok(p)) => p.clone(),
        Ok(Err(_)) => return Err("transport.closed"),
        Err(_) => return Err("pair.timeout"),
    };
    let pairing = pairing.ok_or("pair.timeout")?;
    pairing.open(name, deadline).await
}

impl Pairing {
    /// Pairing for the node `me` over its `link`, writing the allowlist through `files` (the
    /// host's `open` handle saves with the same owner).
    pub(crate) fn new(
        me: NodeId,
        link: LinkHandle,
        files: WorkerFiles,
        open: lattice_worker::Pairing,
    ) -> Self {
        let home = link.home();
        Self {
            me,
            link,
            files,
            home,
            open,
        }
    }

    /// Rules 1–4: needs the own contact first, then opens the pairing and answers with the
    /// connect info.
    async fn open(&self, name: Option<String>, deadline: Instant) -> Result<Reply, &'static str> {
        let contact = self.own_contact(deadline).await?;
        let name = name.unwrap_or_else(|| self.files.current().name().to_owned());
        let (id, key) = random_pair()?;
        let info = ConnectInfo::new(contact.clone(), id, key.clone());
        self.open
            .open(id, key, name)
            .await
            .map_err(|()| "worker.busy")?;
        tracing::info!(contact = %contact, pair_id = %id, "pairing opened");
        Ok(Reply::Connect {
            info: info.encode(),
        })
    }

    /// This worker's contact: its public address once registered, or its `ip:port` on the
    /// default route with relay `none` (specs/core/01-connectivity.md, rules 17–18; D54).
    async fn own_contact(&self, deadline: Instant) -> Result<Contact, &'static str> {
        if let RelayAddr::Relay { at } = self.files.current().relay()
            && self.home.borrow().is_some()
        {
            registered(self.home.clone(), deadline).await?;
            return Ok(Contact::new(self.me, at.clone()));
        }
        let ip = self
            .link
            .advertise_ip(None)
            .map_err(|_| "transport.unreachable")?;
        let port = self.link.local_addr().port();
        let at = HostPort::from_addr(SocketAddr::new(ip, port)).map_err(|_| "transport.io")?;
        Ok(Contact::new(self.me, at))
    }
}

/// A fresh pair-id (UUID bytes) and pair-key from the OS RNG: nothing derives them.
fn random_pair() -> Result<(PairId, PairKey), &'static str> {
    use std::io::Read;
    let mut id = [0u8; 16];
    let mut key = [0u8; 32];
    let mut urandom = std::fs::File::open("/dev/urandom").map_err(|_| "pair.rng")?;
    urandom.read_exact(&mut id).map_err(|_| "pair.rng")?;
    urandom.read_exact(&mut key).map_err(|_| "pair.rng")?;
    Ok((PairId::new(id), PairKey::new(key)))
}

/// Waits for `REG_OK` at the home relay.
async fn registered(
    mut home: watch::Receiver<Option<RelayStatus>>,
    deadline: Instant,
) -> Result<(), &'static str> {
    loop {
        let status = *home.borrow_and_update();
        match status.map(|s| s.registration()) {
            Some(Registration::Registered { .. }) => return Ok(()),
            Some(Registration::Registering) | None => {}
        }
        match timeout_at(deadline, home.changed()).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return Err("transport.closed"),
            Err(_) => return Err("relay.timeout"),
        }
    }
}

#[cfg(test)]
mod tests;
