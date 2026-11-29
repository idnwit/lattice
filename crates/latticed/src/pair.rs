//! `AddDeck` on the control socket: the worker side of pairing (specs/01-pairing.md,
//! rules 5–11; D53).
//!
//! One task with one deadline, `PAIR_TIMEOUT`: decode the invite, wait for this worker's
//! own contact, dial the deck at the invite's contact on the running transport, then run
//! the round trip ([`lattice_worker::pair`]). The code holds the secret: it is never logged.

use std::net::SocketAddr;
use std::sync::Arc;

use lattice_control::{RelayPlan, Reply};
use lattice_key::NodeId;
use lattice_quic::QuicTransport;
use lattice_sync_proto::{Contact, Invite, PAIR_TIMEOUT, PublicAddr};
use lattice_transport::{Registration, RelayStatus, TransportError};
use lattice_worker::{DecksFile, WorkerCard};
use tokio::sync::watch;
use tokio::time::{Instant, timeout_at};

use crate::config::ConfigStore;

/// What pairing needs from the running daemon; published once the transport is bound.
pub(crate) struct Pairing {
    transport: Arc<QuicTransport>,
    store: Arc<ConfigStore>,
    decks: DecksFile,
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
    /// Pairing over the bound `transport`, writing the allowlist `decks`.
    pub(crate) fn new(
        transport: Arc<QuicTransport>,
        store: Arc<ConfigStore>,
        decks: DecksFile,
    ) -> Self {
        let home = transport
            .home_relay_handle()
            .as_ref()
            .and_then(lattice_quic::HomeRelayHandle::status);
        Self {
            transport,
            store,
            decks,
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
        let name = name.unwrap_or_else(|| self.store.current().name().to_owned());
        tracing::info!(%deck, via = %invite.contact(), "pairing with deck");
        self.learn(deck, invite.contact()).await?;
        // Rule 7: dial the deck, pinned to its NodeId, on a new connection.
        let conn = timeout_at(deadline, self.transport.connect_new(deck))
            .await
            .map_err(|_| "pair.timeout")?
            .map_err(|e: TransportError| e.code())?;
        let me = WorkerCard { name, contact };
        let paired = lattice_worker::pair(&conn, invite, &me, &self.decks, deadline)
            .await
            .map_err(|e| e.code())?;
        Ok(Reply::Paired {
            deck: paired.id,
            name: paired.name,
            contact: invite.contact().clone(),
        })
    }

    /// This worker's contact: its public address once registered, or `ip:port` with relay
    /// `none` (specs/02-connectivity.md, rule 18).
    async fn own_contact(
        &self,
        deck: &Contact,
        deadline: Instant,
    ) -> Result<Contact, &'static str> {
        if let RelayPlan::Relay { at, .. } = self.store.current().relay()
            && let Some(home) = self.home.clone()
        {
            let relay_id = registered(home, deadline).await?;
            return Ok(Contact::Relay(PublicAddr::new(at.clone(), relay_id)));
        }
        let toward = match deck {
            Contact::Direct(addr) => Some(addr.ip()),
            Contact::Relay(_) => None,
        };
        let ip = lattice_quic::advertise_ip(toward).map_err(|_| "transport.unreachable")?;
        let port = self.transport.local_addr().map_err(|e| e.code())?.port();
        Ok(Contact::Direct(SocketAddr::new(ip, port)))
    }

    /// Tells the transport where the deck is (rule 7).
    async fn learn(&self, deck: NodeId, contact: &Contact) -> Result<(), &'static str> {
        match contact {
            Contact::Direct(addr) => self.transport.add_peer(deck, *addr),
            Contact::Relay(p) => {
                let local = self.transport.local_addr().map_err(|e| e.code())?;
                let addr = resolve(p, local).await?;
                self.transport.add_peer_relay(deck, addr, p.relay_id());
            }
        }
        Ok(())
    }
}

/// Waits for `REG_OK` at the home relay; the relay id it registered with.
async fn registered(
    mut home: watch::Receiver<RelayStatus>,
    deadline: Instant,
) -> Result<NodeId, &'static str> {
    loop {
        let status = *home.borrow_and_update();
        match (status.registration(), status.relay_id()) {
            (Registration::Registered { .. }, Some(id)) => return Ok(id),
            (Registration::Failed(e), _) => return Err(e.code()),
            _ => {}
        }
        match timeout_at(deadline, home.changed()).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return Err("transport.closed"),
            Err(_) => return Err("relay.timeout"),
        }
    }
}

/// The first address of the deck's relay in the family of `local`, the transport's socket
/// (`relay.unresolved` when there is none).
async fn resolve(p: &PublicAddr, local: SocketAddr) -> Result<SocketAddr, &'static str> {
    let host = p.at().host().to_string();
    let mut addrs = tokio::net::lookup_host((host.as_str(), p.at().port()))
        .await
        .map_err(|_| "relay.unresolved")?;
    addrs
        .find(|a| a.is_ipv4() == local.is_ipv4())
        .ok_or("relay.unresolved")
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::{NodeKey, SecretKeyBytes};
    use lattice_sync_proto::PairSecret;

    fn code() -> String {
        let deck = NodeKey::from_secret(SecretKeyBytes::new([4; 32])).node_id();
        let contact = Contact::Direct("127.0.0.1:9".parse().unwrap());
        Invite::new(deck, contact, PairSecret::new([1; 32])).encode()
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
