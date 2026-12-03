//! The deck's one transport and its address (specs/02-connectivity.md, rules 17–19b;
//! specs/10-settings.md, rules 29–31; D54). No NSH: the pairing and link tasks drive it.
//!
//! [`DeckNet::bind`] reads `lattice.connectivity.relay` from `deck/settings.toml`. With a
//! relay it binds a relay-mode transport registered there; with `none`, a direct-only one.
//! Pairing serves on it and links dial from it, so the deck holds one registration per
//! relay (01-transport.md, Connect sequence step 8). Every link, relay or direct, goes over
//! this one socket: [`LinkHandle::reach`], then `connect` on its session (15-link.md,
//! rule 19). The link's handle holds the relay config and trusts the paired workers
//! ([`crate::trust`]).

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use lattice_deck_core::{DeckFiles, DeckRelay, PairedWorker, WorkerLink};
use lattice_key::NodeId;
use lattice_link::{HomeRelay, LinkConfig, LinkHandle, Registration, RelayStatus};
use lattice_quic::{QuicConn, QuicTransport};
use lattice_sync_proto::{Contact, HostPort};
use lattice_transport::{PathKind, Transport};
use tokio::sync::watch;

/// The deck's transport and what it was bound with.
pub(crate) struct DeckNet {
    files: DeckFiles,
    transport: Arc<QuicTransport>,
    /// The node's address, advertised IP and relay statuses.
    link: LinkHandle,
    /// The paired workers' NodeIds, which the link trusts.
    paired: watch::Sender<Vec<NodeId>>,
    /// The home relay's `host:port` and status; `None` with relay `none`.
    home: Option<(HostPort, watch::Receiver<Option<RelayStatus>>)>,
    /// The home relay was unpinned at bind: its first contact pins it (rule 31).
    pin_home: bool,
}

impl DeckNet {
    /// Binds the deck transport on `0.0.0.0:0` with the deck key and the relay setting.
    ///
    /// # Errors
    ///
    /// A code: `deck.key`, `relay.unresolved`, or the transport's.
    pub(crate) async fn bind(files: DeckFiles) -> Result<Self, String> {
        let settings = files.settings();
        let key = files.node_key().map_err(|_| "deck.key".to_owned())?;
        let bind = SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), 0);
        let (config, at) = match settings.relay() {
            DeckRelay::None => (LinkConfig::direct_lan(key, bind), None),
            DeckRelay::Relay { at, .. } => {
                let addr = resolve(at, "relay.unresolved").await?;
                let relay = match settings.home_id() {
                    Some(id) => HomeRelay::new(addr, id),
                    None => HomeRelay::unpinned(addr),
                };
                (LinkConfig::relay(key, relay, bind), Some(at.clone()))
            }
        };
        let code = |e: lattice_transport::TransportError| e.code().to_owned();
        let (parts, link) = lattice_link::bind(config).await.map_err(code)?;
        let transport = QuicTransport::start(parts).map_err(code)?;
        let status = link.home();
        let (paired, list) = watch::channel(crate::trust::paired(&files).unwrap_or_default());
        tokio::spawn(crate::trust::follow(link.clone(), list));
        tracing::info!(relay = %settings.relay(), "deck transport bound");
        Ok(Self {
            files,
            transport: Arc::new(transport),
            link,
            paired,
            home: at.map(|at| (at, status)),
            pin_home: settings.home_id().is_none(),
        })
    }

    /// A worker paired: the link trusts the new list (15-link.md › Handle).
    pub(crate) fn workers_changed(&self) {
        crate::trust::reread(&self.files, &self.paired);
    }

    /// The transport pairing serves on.
    pub(crate) fn transport(&self) -> &Arc<QuicTransport> {
        &self.transport
    }

    /// The deck's contact (rules 17–18): its public address once registered at its home
    /// relay, else `<advertised ip>:<port>`. Pins the home relay on first contact.
    ///
    /// # Errors
    ///
    /// A relay id error code (`relay.id_changed`, `relay.no_id`), which ends an invite
    /// (specs/01-pairing.md, rule 2); `pair.no_route` or a transport code with relay `none`.
    /// A relay timeout is no error: this waits.
    pub(crate) async fn contact(&self) -> Result<Contact, String> {
        let me = self.transport.local_id();
        let Some((at, status)) = &self.home else {
            let ip = self
                .link
                .advertise_ip(None)
                .map_err(|_| "pair.no_route".to_owned())?;
            let port = self.link.local_addr().port();
            let at = HostPort::from_addr(SocketAddr::new(ip, port))
                .map_err(|_| "transport.io".to_owned())?;
            return Ok(Contact::new(me, at));
        };
        let mut status = status.clone();
        loop {
            let now = *status.borrow_and_update();
            match now.map(|s| (s.registration(), s.relay_id())) {
                Some((Registration::Registered { .. }, id)) => {
                    self.keep_home_pin(at, id);
                    return Ok(Contact::new(me, at.clone()));
                }
                Some((Registration::Failed(e), _)) => return Err(e.code().to_owned()),
                Some((Registration::Registering, _)) | None => {}
            }
            if status.changed().await.is_err() {
                return Err("transport.closed".to_owned());
            }
        }
    }

    /// Writes the home relay's pin once, after its first contact (rule 31).
    fn keep_home_pin(&self, at: &HostPort, id: Option<NodeId>) {
        let Some(id) = id.filter(|_| self.pin_home) else {
            return;
        };
        if self.files.settings().pin(at).is_none() {
            self.save_pin(at, id);
        }
    }

    /// Opens a link to `worker` at its saved contact by the dial flow (rule 19b), with the
    /// pin of its `host:port`. A pin learned through the reach is saved (rules 21 and 21a);
    /// a direct answer there removes a pin for that `host:port` (rule 19b step 2a).
    ///
    /// # Errors
    ///
    /// A code: `transport.unresolved`, the transport's, or the link's.
    pub(crate) async fn dial(&self, worker: &PairedWorker) -> Result<WorkerLink<QuicConn>, String> {
        let at = worker.contact.at();
        let addr = resolve(at, "transport.unresolved").await?;
        let pin = self.files.settings().pin(at);
        let reached = self
            .link
            .reach(worker.id(), addr, pin)
            .await
            .map_err(|e| e.code().to_owned())?;
        if let Some(id) = reached.relay_id() {
            self.save_pin(at, id);
        } else if pin.is_some() && reached.kind() == PathKind::Direct {
            self.drop_pin(at);
        }
        let conn = self
            .transport
            .connect(worker.id())
            .await
            .map_err(|e| e.code().to_owned())?;
        let local = self.transport.local_id();
        WorkerLink::open(conn, local, worker.id())
            .await
            .map_err(|e| e.code().to_owned())
    }

    /// Removes the pin of a `host:port` where the node itself answered (rule 19b step 2a;
    /// specs/10-settings.md, rule 31a). Sync file I/O, as [`DeckNet::save_pin`].
    fn drop_pin(&self, at: &HostPort) {
        match self.files.remove_relay_pin(at) {
            Ok(()) => {
                tracing::info!(relay = %at, "relay id pin removed: the node answered directly")
            }
            Err(e) => {
                tracing::warn!(relay = %at, kind = %e.kind(), code = "settings.write", "relay id pin not removed")
            }
        }
    }

    /// Sync file I/O on the caller's thread: one tiny write per first contact.
    fn save_pin(&self, at: &HostPort, id: NodeId) {
        match self.files.add_relay_pin(at, id) {
            Ok(()) => {
                tracing::info!(relay = %at, relay_id = %id, "relay id pinned on first contact")
            }
            Err(e) => {
                tracing::warn!(relay = %at, kind = %e.kind(), code = "settings.write", "relay id pin not saved")
            }
        }
    }
}

/// The first IPv4 address of `at` in resolver order: the deck socket binds IPv4
/// (specs/02-connectivity.md, rule 19a step 1). `code` names the failure.
async fn resolve(at: &HostPort, code: &str) -> Result<SocketAddr, String> {
    let host = at.host().to_string();
    let mut addrs = tokio::net::lookup_host((host.as_str(), at.port()))
        .await
        .map_err(|_| code.to_owned())?;
    addrs
        .find(SocketAddr::is_ipv4)
        .ok_or_else(|| code.to_owned())
}

#[cfg(test)]
mod tests;
