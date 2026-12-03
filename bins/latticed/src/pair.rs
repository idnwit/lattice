//! `AddDeck` on the control socket: the worker side of pairing (specs/01-pairing.md,
//! rules 5–11; D53).
//!
//! One task with one deadline, `PAIR_TIMEOUT`: decode the invite, wait for this worker's
//! own contact, dial the deck at the invite's contact by the dial rule
//! (`QuicTransport::dial_at`; specs/02-connectivity.md, rule 19a), then run the round trip
//! ([`lattice_worker::pair`]). The code holds the secret: it is never logged.

use std::net::SocketAddr;
use std::sync::Arc;

use lattice_control::{RelayPlan, Reply};
use lattice_link::{LinkHandle, Registration, RelayStatus};
use lattice_quic::QuicTransport;
use lattice_sync_proto::{Contact, HostPort, Invite, PAIR_TIMEOUT};
use lattice_transport::{Transport, TransportError};
use lattice_worker::{PairedDeck, WorkerCard};
use tokio::sync::watch;
use tokio::time::{Instant, timeout_at};

use crate::files::WorkerFiles;
use crate::pins::{PinChange, Pins, after_dial};

/// What pairing needs from the running daemon; published once the transport is bound.
///
/// The ids of the decks' relays, pinned on first contact, live in [`Pins`] for the life of
/// `latticed` (specs/02-connectivity.md, rule 21; D54).
pub(crate) struct Pairing {
    transport: Arc<QuicTransport>,
    /// The node's address, advertised IP and home relay status.
    link: LinkHandle,
    pins: Pins,
    /// The config, and the owner that writes the allowlist `worker/decks`.
    files: WorkerFiles,
    /// The home registration's status; `None` in direct mode.
    home: Option<watch::Receiver<RelayStatus>>,
}

/// The daemon's pairing state as the control socket sees it: `None` until bound.
pub(crate) type PairingSlot = watch::Receiver<Option<Arc<Pairing>>>;

/// Answers `AddDeck{code, name}`: `Paired{deck, name, contact}` or `Failed{code}`.
pub(crate) async fn add_deck(slot: PairingSlot, code: String, name: Option<String>) -> Reply {
    let deadline = Instant::now() + PAIR_TIMEOUT;
    match run(slot, &code, name, deadline).await {
        Ok(reply) => reply,
        Err(code) => {
            tracing::info!(code, "pairing failed");
            Reply::failed(code)
        }
    }
}

async fn run(
    mut slot: PairingSlot,
    code: &str,
    name: Option<String>,
    deadline: Instant,
) -> Result<Reply, &'static str> {
    let invite = Invite::decode(code).map_err(|e| e.code())?;
    // The guard of `wait_for` is dropped at the end of this statement, before any await.
    let pairing = match timeout_at(deadline, slot.wait_for(Option::is_some)).await {
        Ok(Ok(p)) => p.clone(),
        Ok(Err(_)) => return Err("transport.closed"),
        Err(_) => return Err("pair.timeout"),
    };
    let pairing = pairing.ok_or("pair.timeout")?;
    pairing.pair(&invite, name, deadline).await
}

impl Pairing {
    /// Pairing over the bound `transport` and its `link`, writing the allowlist through
    /// `files`.
    pub(crate) fn new(transport: Arc<QuicTransport>, link: LinkHandle, files: WorkerFiles) -> Self {
        let home = link.home();
        Self {
            transport,
            link,
            pins: Pins::spawn(),
            files,
            home,
        }
    }

    async fn pair(
        &self,
        invite: &Invite,
        name: Option<String>,
        deadline: Instant,
    ) -> Result<Reply, &'static str> {
        let deck = invite.deck();
        // Rule 6: no request before this worker has its own contact.
        let contact = self.own_contact(invite.contact(), deadline).await?;
        let name = name.unwrap_or_else(|| self.files.current().name().to_owned());
        tracing::info!(%deck, via = %invite.contact(), "pairing with deck");
        // Rule 7: dial the deck, pinned to its NodeId, on a new connection.
        let conn = timeout_at(deadline, self.dial(invite.contact()))
            .await
            .map_err(|_| "pair.timeout")??;
        let me = WorkerCard { name, contact };
        let save = |deck: PairedDeck| self.files.add_deck(deck.id, deck.name);
        let paired = lattice_worker::pair(&conn, invite, &me, save, deadline)
            .await
            .map_err(|e| e.code())?;
        Ok(Reply::Paired {
            deck: paired.id,
            name: paired.name,
            contact: invite.contact().clone(),
        })
    }

    /// This worker's contact: its public address once registered, or its `ip:port` with
    /// relay `none` (specs/02-connectivity.md, rules 17–18; D54).
    async fn own_contact(
        &self,
        deck: &Contact,
        deadline: Instant,
    ) -> Result<Contact, &'static str> {
        let me = self.transport.local_id();
        if let RelayPlan::Relay { at, .. } = self.files.current().relay()
            && let Some(home) = self.home.clone()
        {
            registered(home, deadline).await?;
            return Ok(Contact::new(me, at.clone()));
        }
        let toward = deck.at().host().ip();
        let ip = self
            .link
            .advertise_ip(toward)
            .map_err(|_| "transport.unreachable")?;
        let port = self.link.local_addr().port();
        let at = HostPort::from_addr(SocketAddr::new(ip, port)).map_err(|_| "transport.io")?;
        Ok(Contact::new(me, at))
    }

    /// Dials the deck at `contact` by the dial rule with the pin of its `host:port`; keeps a
    /// pin learned through an opened dial, and drops the pin of a `host:port` where the deck
    /// answered directly (rules 19a, 21 and 21a).
    async fn dial(&self, contact: &Contact) -> Result<lattice_quic::QuicConn, &'static str> {
        let addr = resolve(contact.at(), self.link.local_addr()).await?;
        let host = contact.at().to_string();
        let pin = self.pins.get(&host).await;
        let dialed = self
            .transport
            .dial_at(contact.node(), addr, pin)
            .await
            .map_err(|e: TransportError| e.code())?;
        let change = after_dial(dialed.learned(), dialed.path());
        if let PinChange::Set(id) = change {
            tracing::info!(relay = %contact.at(), relay_id = %id, "deck relay pinned on first contact");
        }
        self.pins.apply(&host, change).await;
        Ok(dialed.into_conn())
    }
}

/// Waits for `REG_OK` at the home relay.
async fn registered(
    mut home: watch::Receiver<RelayStatus>,
    deadline: Instant,
) -> Result<(), &'static str> {
    loop {
        let status = *home.borrow_and_update();
        match status.registration() {
            Registration::Registered { .. } => return Ok(()),
            Registration::Failed(e) => return Err(e.code()),
            Registration::Registering => {}
        }
        match timeout_at(deadline, home.changed()).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return Err("transport.closed"),
            Err(_) => return Err("relay.timeout"),
        }
    }
}

/// The first address, in resolver order, of the deck's `host:port` in the family of
/// `local`, the transport's socket (specs/02-connectivity.md, rule 19a step 1;
/// `transport.unresolved` when there is none).
async fn resolve(at: &HostPort, local: SocketAddr) -> Result<SocketAddr, &'static str> {
    let host = at.host().to_string();
    let mut addrs = tokio::net::lookup_host((host.as_str(), at.port()))
        .await
        .map_err(|_| "transport.unresolved")?;
    addrs
        .find(|a| a.is_ipv4() == local.is_ipv4())
        .ok_or("transport.unresolved")
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::{NodeKey, SecretKeyBytes};
    use lattice_sync_proto::PairSecret;

    fn code() -> String {
        let deck = NodeKey::from_secret(SecretKeyBytes::new([4; 32])).node_id();
        let contact = Contact::new(deck, "127.0.0.1:9".parse().unwrap());
        Invite::new(contact, PairSecret::new([1; 32])).encode()
    }

    /// specs/01-pairing.md, CLI table: `pair.invalid_code`.
    #[tokio::test]
    async fn a_malformed_code_is_invalid() {
        let (_tx, slot) = watch::channel(None);
        let reply = add_deck(slot, "lattice1:zz".to_owned(), None).await;
        assert_eq!(reply, Reply::failed("pair.invalid_code"));
    }

    /// specs/01-pairing.md, rule 5: one deadline, `PAIR_TIMEOUT`, from the request on.
    #[tokio::test(start_paused = true)]
    async fn a_daemon_that_never_binds_times_out() {
        let (_tx, slot) = watch::channel(None);
        let started = Instant::now();
        let reply = add_deck(slot, code(), None).await;
        assert_eq!(reply, Reply::failed("pair.timeout"));
        assert_eq!(started.elapsed(), PAIR_TIMEOUT);
    }
}
