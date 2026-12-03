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
//!
//! The home relay and `direct` change live (specs/10-settings.md, rule 29a;
//! specs/02-connectivity.md, rule 20a): [`DeckNet::set_relay`] and [`DeckNet::set_direct`],
//! called only by the connectivity owner ([`crate::connectivity`]). The home `host:port`
//! the contact names is a `watch` that only [`DeckNet::set_relay`] writes.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use lattice_deck_core::DeckSettings;
use lattice_deck_core::{DeckFiles, DeckRelay, PairedWorker, WorkerLink};
use lattice_key::NodeId;
use lattice_link::{Direct, HomeRelay, LinkConfig, LinkHandle, Registration};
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
    /// The home relay's `host:port`; `None` with relay `none`. Written only by
    /// [`DeckNet::set_relay`]; its status is the link's home watch.
    home: watch::Sender<Option<HostPort>>,
    /// The relay and direct settings it was bound with.
    bound_with: (DeckRelay, bool),
}

/// The link's `direct` switch for the setting (13-path-control.md, rule 37).
pub(crate) fn direct_of(on: bool) -> Direct {
    if on { Direct::On } else { Direct::Off }
}

/// The home relay the link registers at for `settings`, at `addr`: with the URL id or the
/// pin, else unpinned (rule 29).
fn home_relay(settings: &DeckSettings, addr: SocketAddr) -> HomeRelay {
    match settings.home_id() {
        Some(id) => HomeRelay::new(addr, id),
        None => HomeRelay::unpinned(addr),
    }
}

impl DeckNet {
    /// Binds the deck transport on `0.0.0.0:0` with the deck key and the relay setting. A
    /// home relay whose name does not resolve binds without a home: the connectivity owner
    /// shows `relay.unresolved` and tries again ([`DeckNet::set_relay`]).
    ///
    /// # Errors
    ///
    /// A code: `deck.key`, or the transport's.
    pub(crate) async fn bind(files: DeckFiles) -> Result<Self, String> {
        let settings = files.settings();
        let key = files.node_key().map_err(|_| "deck.key".to_owned())?;
        let bind = SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), 0);
        let (config, at) = match settings.relay() {
            DeckRelay::None => (LinkConfig::direct_lan(key, bind), None),
            DeckRelay::Relay { at, .. } => match resolve(at, RELAY_UNRESOLVED).await {
                Ok(addr) => {
                    let relay = home_relay(&settings, addr);
                    (LinkConfig::relay(key, relay, bind), Some(at.clone()))
                }
                Err(code) => {
                    tracing::warn!(relay = %at, code, "home relay unresolved: bound without it");
                    (LinkConfig::direct_lan(key, bind), Some(at.clone()))
                }
            },
        };
        let config = config.with_direct(direct_of(settings.direct()));
        let code = |e: lattice_transport::TransportError| e.code().to_owned();
        let (parts, link) = lattice_link::bind(config).await.map_err(code)?;
        let transport = QuicTransport::start(parts).map_err(code)?;
        let (paired, list) = watch::channel(crate::trust::paired(&files).unwrap_or_default());
        tokio::spawn(crate::trust::follow(link.clone(), list));
        tracing::info!(relay = %settings.relay(), direct = settings.direct(), "deck transport bound");
        Ok(Self {
            files,
            transport: Arc::new(transport),
            link,
            paired,
            home: watch::Sender::new(at),
            bound_with: (settings.relay().clone(), settings.direct()),
        })
    }

    /// The relay and direct settings it was bound with.
    pub(crate) fn bound_with(&self) -> (DeckRelay, bool) {
        self.bound_with.clone()
    }

    /// The link's handle: its home status, `Test relay`.
    pub(crate) fn link(&self) -> &LinkHandle {
        &self.link
    }

    /// Moves the home registration to the relay of `settings`, live (specs/10-settings.md,
    /// rule 29a): registers at `addr` at once, or ends it for `none`. `addr` is the relay's
    /// address as resolved beforehand ([`resolve_relay`]), off the owner's loop. Returns the
    /// address the link registers at.
    ///
    /// # Errors
    ///
    /// `relay.unresolved` (`addr` is `None`): the home registration ends, and the contact
    /// waits for a relay that registers.
    pub(crate) async fn set_relay(
        &self,
        settings: &DeckSettings,
        addr: Option<SocketAddr>,
    ) -> Result<Option<SocketAddr>, &'static str> {
        let DeckRelay::Relay { at, .. } = settings.relay() else {
            self.home.send_replace(None);
            self.applied(self.link.clear_home().await, "home relay cleared");
            return Ok(None);
        };
        self.home.send_replace(Some(at.clone()));
        let Some(addr) = addr else {
            self.applied(self.link.clear_home().await, "home relay unresolved");
            return Err(RELAY_UNRESOLVED);
        };
        let relay = home_relay(settings, addr);
        self.applied(self.link.set_home(relay).await, "home relay set");
        Ok(Some(addr))
    }

    /// Turns direct paths on or off, live (13-path-control.md, rule 37).
    pub(crate) async fn set_direct(&self, on: bool) {
        self.applied(
            self.link.set_direct(direct_of(on)).await,
            "direct paths set",
        );
    }

    /// Logs a live change: applied, or the node is gone.
    fn applied(&self, done: bool, what: &'static str) {
        if done {
            tracing::info!(what, "connectivity applied live");
        } else {
            tracing::warn!(
                what,
                code = "transport.closed",
                "connectivity not applied: the node is gone"
            );
        }
    }

    /// `<advertised ip>:<port>`: the contact with relay `none` (rule 17).
    pub(crate) fn direct_contact(&self) -> Option<SocketAddr> {
        let ip = self.link.advertise_ip(None).ok()?;
        Some(SocketAddr::new(ip, self.link.local_addr().port()))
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
        // The guard ends with this statement.
        let home = self.home.borrow().clone();
        let Some(at) = home else {
            let addr = self
                .direct_contact()
                .ok_or_else(|| "pair.no_route".to_owned())?;
            let at = HostPort::from_addr(addr).map_err(|_| "transport.io".to_owned())?;
            return Ok(Contact::new(me, at));
        };
        let mut status = self.link.home();
        loop {
            let now = *status.borrow_and_update();
            match now.map(|s| (s.registration(), s.relay_id())) {
                Some((Registration::Registered { .. }, id)) => {
                    self.keep_home_pin(&at, id).await;
                    return Ok(Contact::new(me, at));
                }
                Some((Registration::Failed(e), _)) => return Err(e.code().to_owned()),
                Some((Registration::Registering, _)) | None => {}
            }
            if status.changed().await.is_err() {
                return Err("transport.closed".to_owned());
            }
        }
    }

    /// Writes the home relay's pin once, after its first contact (rule 31): only for a relay
    /// URL without an id, and never over a pin. On the blocking pool: the file is read and
    /// written there.
    async fn keep_home_pin(&self, at: &HostPort, id: Option<NodeId>) {
        let at = at.clone();
        self.on_disk(move |files| {
            let settings = files.settings();
            let home = matches!(settings.relay(), DeckRelay::Relay { at: a, id: None } if *a == at);
            if let Some(id) = id.filter(|_| home && settings.pin(&at).is_none()) {
                pin_saved(&at, id, files.add_relay_pin(&at, id));
            }
        })
        .await;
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
        let key = at.clone();
        let pin = self
            .on_disk(move |f| f.settings().pin(&key))
            .await
            .flatten();
        let reached = self
            .link
            .reach(worker.id(), addr, pin)
            .await
            .map_err(|e| e.code().to_owned())?;
        if let Some(id) = reached.relay_id() {
            self.save_pin(at, id).await;
        } else if pin.is_some() && reached.kind() == PathKind::Direct {
            self.drop_pin(at).await;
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
    /// specs/10-settings.md, rule 31a). On the blocking pool.
    async fn drop_pin(&self, at: &HostPort) {
        let at = at.clone();
        self.on_disk(move |f| match f.remove_relay_pin(&at) {
            Ok(()) => {
                tracing::info!(relay = %at, "relay id pin removed: the node answered directly")
            }
            Err(e) => {
                tracing::warn!(relay = %at, kind = %e.kind(), code = "settings.write", "relay id pin not removed")
            }
        })
        .await;
    }

    /// Saves the pin a reach learned (rules 21 and 21a). On the blocking pool.
    async fn save_pin(&self, at: &HostPort, id: NodeId) {
        let at = at.clone();
        self.on_disk(move |f| pin_saved(&at, id, f.add_relay_pin(&at, id)))
            .await;
    }

    /// Runs `job` on the files on the blocking pool: the caller's thread never waits on the
    /// disk. `None` when the task failed (logged).
    async fn on_disk<T: Send + 'static>(
        &self,
        job: impl FnOnce(&DeckFiles) -> T + Send + 'static,
    ) -> Option<T> {
        let files = self.files.clone();
        match tokio::task::spawn_blocking(move || job(&files)).await {
            Ok(out) => Some(out),
            Err(e) => {
                tracing::warn!(error = %e, "deck file task failed");
                None
            }
        }
    }
}

/// Logs a pin write.
fn pin_saved(at: &HostPort, id: NodeId, done: std::io::Result<()>) {
    match done {
        Ok(()) => tracing::info!(relay = %at, relay_id = %id, "relay id pinned"),
        Err(e) => {
            tracing::warn!(relay = %at, kind = %e.kind(), code = "settings.write", "relay id pin not saved")
        }
    }
}

/// Code of a home relay whose host does not resolve.
pub(crate) const RELAY_UNRESOLVED: &str = "relay.unresolved";

/// The home relay's address for [`DeckNet::set_relay`]; `None` when it does not resolve.
/// `Send`: it runs in a task of its own, so a slow lookup stalls nothing.
pub(crate) async fn resolve_relay(at: HostPort) -> Option<SocketAddr> {
    resolve(&at, RELAY_UNRESOLVED).await.ok()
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
