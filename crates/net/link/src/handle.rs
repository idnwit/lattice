//! The node's operator handle and its owner-side ends (15-link.md › Handle): how a node is
//! bound ([`LinkConfig`], [`bind`]), what the owner task drains ([`LinkPort`]), and what
//! the bins hold ([`LinkHandle`]). Tokio only; the sans-IO `core` never sees it.

use crate::advertise;
use crate::core::link::{LinkCall, LinkReply, Reached, Trusted};
use crate::core::relay::{HomeRelay, Registration, RelayStatus};
use crate::lan::Lan;
use crate::socket::LinkSocket;
use lattice_key::{NodeId, NodeKey};
use lattice_transport::TransportError;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, watch};

/// Pending handle requests per node (12-node.md, rule 16; proposed).
const CALL_CAPACITY: usize = 64;

/// A [`LinkConfig`] was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// Direct-only mode binds loopback addresses only.
    NonLoopbackBind,
}

impl ConfigError {
    /// Stable code for logs and the UI.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NonLoopbackBind => "link.non_loopback_bind",
        }
    }
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NonLoopbackBind => f.write_str("direct-only mode binds loopback only"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Everything needed to bind a node: its key, its home relay or none, its UDP address.
#[derive(Debug)]
pub struct LinkConfig {
    key: Arc<NodeKey>,
    home: Option<HomeRelay>,
    bind: SocketAddr,
}

impl LinkConfig {
    /// Relay mode: registered at `relay` (01-transport.md, Connect sequence).
    pub fn relay(key: NodeKey, relay: HomeRelay, bind: SocketAddr) -> Self {
        Self {
            key: Arc::new(key),
            home: Some(relay),
            bind,
        }
    }

    /// Direct-only mode on loopback (ROADMAP M1.5): no relay, no hole punching.
    ///
    /// Security: a worker behind it serves any key that completes the handshake, so this
    /// mode refuses to bind anything but loopback.
    ///
    /// # Errors
    ///
    /// [`ConfigError::NonLoopbackBind`] when `bind` is not a loopback address (`0.0.0.0` and
    /// `[::]` included).
    pub fn direct(key: NodeKey, bind: SocketAddr) -> Result<Self, ConfigError> {
        if !bind.ip().is_loopback() {
            return Err(ConfigError::NonLoopbackBind);
        }
        Ok(Self::direct_lan(key, bind))
    }

    /// Direct-only mode on any address, LAN included (ROADMAP M1.6, M1.7).
    ///
    /// Security: use it only behind a host that checks every peer: the worker's allowlist
    /// (specs/01-pairing.md, rule 12), or a deck that accepts only pairing connections and
    /// checks their secret.
    pub fn direct_lan(key: NodeKey, bind: SocketAddr) -> Self {
        Self {
            key: Arc::new(key),
            home: None,
            bind,
        }
    }
}

/// One request of a [`LinkHandle`] to the owner task: a [`LinkCall`] for
/// `LinkCore::command`, answered with its [`LinkReply`] unread (15-link.md › Link API).
#[derive(Debug)]
pub struct PortCall {
    /// The request.
    pub call: LinkCall,
    /// Its answer; dropped when the node is gone.
    pub reply: oneshot::Sender<LinkReply>,
}

/// The owner task's ends of the handle: the request channel and the status watches.
#[derive(Debug)]
pub struct LinkPort {
    calls: mpsc::Receiver<PortCall>,
    all: watch::Sender<Vec<RelayStatus>>,
    home: watch::Sender<Option<RelayStatus>>,
}

impl LinkPort {
    /// The next request; `None` once every handle is gone. Cancel-safe.
    pub async fn recv(&mut self) -> Option<PortCall> {
        self.calls.recv().await
    }

    /// A ready request, without waiting.
    pub fn try_recv(&mut self) -> Option<PortCall> {
        self.calls.try_recv().ok()
    }

    /// Publishes every registration's status, the home relay first when there is one
    /// ([`RelayStatus::is_home`]). The home watch changes only when the home status did
    /// (12-node.md, rule 19).
    pub fn publish(&self, statuses: Vec<RelayStatus>) {
        let first = statuses.first().filter(|s| s.is_home()).copied();
        self.home.send_if_modified(|now| {
            let changed = *now != first;
            *now = first;
            changed
        });
        self.all.send_replace(statuses);
    }
}

/// What `QuicTransport::start` takes: the key, the home relay, the bound socket and the
/// owner's ends of the handle.
#[derive(Debug)]
pub struct LinkParts {
    /// The node key.
    pub key: Arc<NodeKey>,
    /// The home relay; `None` in direct-only mode.
    pub home: Option<HomeRelay>,
    /// The node's one UDP socket.
    pub socket: LinkSocket,
    /// Its LAN candidates' lister (13-path-control.md, rule 26).
    pub lan: Lan,
    /// The owner's ends of the [`LinkHandle`].
    pub port: LinkPort,
}

/// The node's operator handle (15-link.md › Handle): home relay, relay statuses, trust,
/// the bound address. Holds no strong reference: the node lives while its transport does.
#[derive(Debug, Clone)]
pub struct LinkHandle {
    calls: mpsc::Sender<PortCall>,
    local_addr: SocketAddr,
    all: watch::Receiver<Vec<RelayStatus>>,
    home: watch::Receiver<Option<RelayStatus>>,
}

/// Binds the node's socket for `cfg`: the parts for `QuicTransport::start` and the handle.
///
/// # Errors
///
/// [`TransportError::Io`] when the socket cannot bind.
pub async fn bind(cfg: LinkConfig) -> Result<(LinkParts, LinkHandle), TransportError> {
    let io = |e: std::io::Error| TransportError::Io(e.to_string());
    let socket = LinkSocket::bind(cfg.bind).await.map_err(io)?;
    let local_addr = socket.local_addr().map_err(io)?;
    let first = cfg
        .home
        .map(|h| RelayStatus::home(h.addr(), h.relay_id(), Registration::Registering));
    let (all_tx, all) = watch::channel(first.into_iter().collect());
    let (home_tx, home) = watch::channel(first);
    let (calls_tx, calls) = mpsc::channel(CALL_CAPACITY);
    let handle = LinkHandle {
        calls: calls_tx,
        local_addr,
        all,
        home,
    };
    let port = LinkPort {
        calls,
        all: all_tx,
        home: home_tx,
    };
    let parts = LinkParts {
        key: cfg.key,
        home: cfg.home,
        lan: Lan::new(local_addr),
        socket,
        port,
    };
    Ok((parts, handle))
}

impl LinkHandle {
    /// Registers at `relay` from now on, on the same socket, also on a node bound without
    /// one (specs/10-settings.md, rules 29a, 35). Returns once the statuses show it; `false`
    /// when the node is gone.
    pub async fn set_home(&self, relay: HomeRelay) -> bool {
        self.home_to(Some(relay)).await
    }

    /// Ends the home registration: relay `none` (specs/10-settings.md, rule 29a). While a
    /// dial or a peer path uses it, it stays as an extra registration (15-link.md › Handle).
    /// Returns once the statuses show it; `false` when the node is gone.
    pub async fn clear_home(&self) -> bool {
        self.home_to(None).await
    }

    async fn home_to(&self, relay: Option<HomeRelay>) -> bool {
        matches!(
            self.ask(LinkCall::SetHome(relay)).await,
            Ok(LinkReply::HomeSet)
        )
    }

    /// Reaches `node` at a contact's resolved `host:port` with the host's pin for it, if any
    /// (16-link-handshake.md, rules 42–50): a session `Transport::connect` then uses
    /// (15-link.md, rule 19). The link keeps no contact or pin past the call.
    ///
    /// # Errors
    ///
    /// `relay.id_mismatch` when the relay at `addr` shows another id than `pin`, else
    /// `transport.unreachable` at the dial budget; [`TransportError::Closed`] when the
    /// node is gone.
    pub async fn reach(
        &self,
        node: NodeId,
        addr: SocketAddr,
        pin: Option<NodeId>,
    ) -> Result<Reached, TransportError> {
        match self.ask(LinkCall::Reach { node, addr, pin }).await? {
            LinkReply::Reached(r) => r,
            LinkReply::Trusted(_) | LinkReply::HomeSet => Err(TransportError::Closed),
        }
    }

    /// Sends `call` to the owner and waits for its answer.
    async fn ask(&self, call: LinkCall) -> Result<LinkReply, TransportError> {
        let (reply, wait) = oneshot::channel();
        self.calls
            .send(PortCall { call, reply })
            .await
            .map_err(|_| TransportError::Closed)?;
        wait.await.map_err(|_| TransportError::Closed)
    }

    /// The home registration's status, updated on each change: the relay id once pinned
    /// (specs/10-settings.md, rule 39), a relay id error. `None` while there is no home
    /// relay; the watch lives as long as the node, across [`Self::set_home`] and
    /// [`Self::clear_home`] (15-link.md › Handle).
    pub fn home(&self) -> watch::Receiver<Option<RelayStatus>> {
        self.home.clone()
    }

    /// Every relay registration's status, the home relay first when there is one
    /// ([`RelayStatus::is_home`]); empty with no home relay until a dial registers at a
    /// peer's relay (specs/02-connectivity.md, Relay status).
    pub fn relay_statuses(&self) -> Vec<RelayStatus> {
        self.all.borrow().clone()
    }

    /// Replaces the trusted set: the host's full paired list (16-link-handshake.md, rules 14,
    /// 32). Over `MAX_TRUSTED` NodeIds it answers [`Trusted::OverCap`] and the previous set
    /// stays.
    ///
    /// # Errors
    ///
    /// [`TransportError::Closed`] when the node is gone.
    pub async fn trust(&self, nodes: Vec<NodeId>) -> Result<Trusted, TransportError> {
        match self.ask(LinkCall::Trust(nodes)).await? {
            LinkReply::Trusted(t) => Ok(t),
            LinkReply::Reached(_) | LinkReply::HomeSet => Err(TransportError::Closed),
        }
    }

    /// The bound UDP address (resolves a `:0` bind).
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// The IP a peer reaches this node at: the interface that routes to `toward` (the
    /// default route for `None`), unless [`ADVERTISE_ENV`](crate::ADVERTISE_ENV) names one
    /// (specs/01-pairing.md, Addresses).
    ///
    /// # Errors
    ///
    /// The OS error when there is no route, or the override does not parse.
    pub fn advertise_ip(&self, toward: Option<IpAddr>) -> std::io::Result<IpAddr> {
        advertise::advertise_ip(toward)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::SecretKeyBytes;

    fn key(seed: u8) -> NodeKey {
        NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
    }

    #[test]
    fn error_codes_are_stable_and_namespaced() {
        assert_eq!(
            ConfigError::NonLoopbackBind.code(),
            "link.non_loopback_bind"
        );
    }

    #[test]
    fn non_loopback_bind_is_refused() {
        for bad in [
            "0.0.0.0:0",
            "[::]:0",
            "192.168.1.10:4433",
            "[2001:db8::1]:0",
        ] {
            let addr = bad.parse().unwrap();
            let got = LinkConfig::direct(key(1), addr).err();
            assert_eq!(got, Some(ConfigError::NonLoopbackBind), "case={bad}");
        }
        for ok in ["127.0.0.1:0", "[::1]:0"] {
            assert!(
                LinkConfig::direct(key(1), ok.parse().unwrap()).is_ok(),
                "case={ok}"
            );
        }
    }

    /// The handle answers what the owner answers; a gone owner fails every call.
    #[tokio::test]
    async fn the_handle_reaches_the_port_until_it_is_gone() {
        let relay = HomeRelay::unpinned("127.0.0.1:9".parse().unwrap());
        let cfg = LinkConfig::relay(key(1), relay, "127.0.0.1:0".parse().unwrap());
        let (mut parts, handle) = bind(cfg).await.unwrap();
        assert_ne!(handle.local_addr().port(), 0, "a :0 bind resolves");
        let home = handle.home();
        let first = home.borrow().unwrap();
        assert_eq!(first.registration(), Registration::Registering);
        assert!(first.is_home());
        assert_eq!(handle.relay_statuses().len(), 1);

        let asked = tokio::spawn({
            let handle = handle.clone();
            async move { handle.trust(vec![key(2).node_id()]).await }
        });
        match parts.port.recv().await {
            Some(PortCall {
                call: LinkCall::Trust(set),
                reply,
            }) => {
                assert_eq!(set, vec![key(2).node_id()]);
                reply.send(LinkReply::Trusted(Trusted::Replaced)).unwrap();
            }
            other => panic!("not a trust call: {other:?}"),
        }
        assert_eq!(asked.await.unwrap(), Ok(Trusted::Replaced));

        drop(parts);
        assert_eq!(handle.trust(Vec::new()).await, Err(TransportError::Closed));
        assert!(!handle.set_home(relay).await, "no node, no home");
        assert!(!handle.clear_home().await, "no node, no clear");
    }

    /// The home watch changes only when the home status did (12-node.md, rule 19).
    #[tokio::test]
    async fn publish_moves_the_home_watch_only_on_a_change() {
        let relay = HomeRelay::unpinned("127.0.0.1:9".parse().unwrap());
        let cfg = LinkConfig::relay(key(1), relay, "127.0.0.1:0".parse().unwrap());
        let (parts, handle) = bind(cfg).await.unwrap();
        let mut home = handle.home();
        let same = handle.relay_statuses();
        let other = RelayStatus::new(
            "127.0.0.1:8".parse().unwrap(),
            None,
            Registration::Registering,
        );
        parts.port.publish([same.clone(), vec![other]].concat());
        assert!(!home.has_changed().unwrap(), "the home status is the same");
        assert_eq!(handle.relay_statuses().len(), 2);
        let observed = "127.0.0.1:7".parse().unwrap();
        let registered =
            RelayStatus::home(relay.addr(), None, Registration::Registered { observed });
        parts.port.publish(vec![registered]);
        assert!(home.has_changed().unwrap());
        assert_eq!(*home.borrow_and_update(), Some(registered));
    }

    /// 15-link.md › Handle: a node bound without a relay has a home watch; it shows a home
    /// relay once one is set, and `None` again once it is cleared, while an extra stays.
    #[tokio::test]
    async fn the_home_watch_exists_without_a_relay() {
        let cfg = LinkConfig::direct(key(1), "127.0.0.1:0".parse().unwrap()).unwrap();
        let (parts, handle) = bind(cfg).await.unwrap();
        let mut home = handle.home();
        assert_eq!(*home.borrow_and_update(), None);
        let at = "127.0.0.1:9".parse().unwrap();
        let set = RelayStatus::home(at, None, Registration::Registering);
        parts.port.publish(vec![set]);
        assert_eq!(*home.borrow_and_update(), Some(set));
        let extra = RelayStatus::new(at, None, Registration::Registering);
        parts.port.publish(vec![extra]);
        assert!(home.has_changed().unwrap());
        assert_eq!(*home.borrow_and_update(), None, "an extra is no home");
        assert_eq!(handle.relay_statuses(), vec![extra]);
    }
}
